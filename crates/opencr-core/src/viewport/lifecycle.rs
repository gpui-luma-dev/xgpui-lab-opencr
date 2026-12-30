//! Keep the current document live until a replacement is fully prepared.
use super::*;
use crate::editor::{ClosePolicy, Lifecycle};

#[derive(Default)]
pub(super) struct Opening {
    generation: u64,
    task: Option<Task<()>>,
    prepared: Option<(SharedString, Photo)>,
    error: Option<SharedString>,
    prompting: bool,
    closing_window: bool,
}

impl Photo {
    fn prepare(path: &std::path::Path, jpeg: bool) -> anyhow::Result<Self> {
        if jpeg {
            return jpeg::Jpeg::open(path).map(Self::Jpeg);
        }
        let frame = decode::decode(path)?;
        // Loading and optional demosaicing can both fail. Never mutate the
        // live GPU image or wait for its replacement inside a session transition.
        let mut develop = Box::new(Develop::new()?);
        develop.load(&frame)?;
        if std::env::var("OPENCR_DEMOSAIC").is_ok_and(|method| method.eq_ignore_ascii_case("bilinear")) {
            develop.set_demosaic(DemosaicMethod::Bilinear)?;
        }
        Ok(Self::Raw(develop, frame.label.into()))
    }
}

impl Viewport {
    pub fn open_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.editor.session().lifecycle() != Lifecycle::Ready || self.opening.closing_window {
            return;
        }
        self.opening.error = None;
        self.opening.generation += 1;
        let generation = self.opening.generation;
        self.opening.prepared = None;
        let name: SharedString = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned()).into();
        if !self.has_image() {
            self.state = State::Loading(name.clone());
        }
        cx.notify();
        let jpeg = self.allow_jpeg
            && path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("jpg") || ext.eq_ignore_ascii_case("jpeg"));
        self.opening.task = Some(cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { Photo::prepare(&path, jpeg) }).await;
            let _ = this.update(cx, |this, cx| this.prepared(generation, name, result, cx));
        }));
    }

    fn prepared(&mut self, generation: u64, name: SharedString, result: anyhow::Result<Photo>, cx: &mut Context<Self>) {
        if generation != self.opening.generation || self.editor.session().lifecycle() != Lifecycle::Ready {
            return;
        }
        self.opening.task = None;
        match result {
            Ok(photo) => {
                self.opening.prepared = Some((name, photo));
                self.try_close(ClosePolicy::IfClean, cx);
            }
            Err(error) => {
                log::error!("opening {name}: {error:#}");
                let message = format!("{error:#}").into();
                if self.has_image() {
                    self.opening.error = Some(message);
                } else {
                    self.state = State::Failed(message);
                }
            }
        }
        cx.notify();
    }

    fn try_close(&mut self, policy: ClosePolicy, cx: &mut Context<Self>) {
        if self.has_image() {
            // Use the ordinary host boundary to retire draft pixels and continue
            // servicing deadlines for accepted file jobs during shutdown.
            self.with_editor(cx, |host| host.close(policy));
        } else {
            self.editor.close(policy).expect("empty viewport has no edits");
            self.finish_replacement(cx);
        }
        cx.notify();
    }

    pub(super) fn finish_replacement(&mut self, cx: &mut Context<Self>) {
        if self.editor.session().lifecycle() == Lifecycle::Closed
            && let Some((name, photo)) = self.opening.prepared.take()
        {
            self.install(photo, cx);
            self.file_name = Some(name);
            self.render_frame(cx);
            self.request_histogram(cx);
            self.request_original(cx);
            cx.notify();
        }
    }

    /// Native close and Quit share the same decision and wait for accepted writes.
    pub fn request_window_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.opening.prompting {
            return false;
        }
        self.opening.error = None;
        self.opening.generation += 1;
        self.opening.task = None;
        self.opening.prepared = None;
        self.opening.closing_window = true;
        self.try_close(ClosePolicy::IfClean, cx);
        if self.editor.session().lifecycle() == Lifecycle::Closed {
            return true;
        }
        self.confirm_discard(window, cx);
        false
    }

    /// Show replacement decisions on the window that owns this viewport.
    pub fn observe_document(view: &gpui::Entity<Self>, window: &mut Window, cx: &mut gpui::App) {
        window
            .observe(view, cx, |view, window, cx| {
                let opening = &view.read(cx).opening;
                if opening.closing_window || opening.prepared.is_some() || opening.error.is_some() {
                    view.update(cx, |v, cx| v.coordinate_close(window, cx));
                }
            })
            .detach();
    }

    fn coordinate_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(error) = self.opening.error.take() {
            drop(window.prompt(gpui::PromptLevel::Warning, "Could not open photo", Some(&error), &["OK"], cx));
        } else if self.opening.closing_window && self.editor.session().lifecycle() == Lifecycle::Closed {
            window.remove_window();
        } else {
            self.confirm_discard(window, cx);
        }
    }

    fn confirm_discard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.opening.prompting
            || self.editor.session().lifecycle() != Lifecycle::Ready
            || (!self.opening.closing_window && self.opening.prepared.is_none())
        {
            return;
        }
        let state = self.editor_snapshot();
        if self.editor.session().can_close_cleanly().is_ok() {
            self.try_close(ClosePolicy::IfClean, cx);
            return;
        }
        let generation = self.opening.generation;
        self.opening.prompting = true;
        let detail = if !state.modified && !state.busy {
            "A different version is being saved. Closing will discard the version on screen."
        } else {
            "Unsaved changes and any edit in progress will be lost."
        };
        let answer = window.prompt(
            gpui::PromptLevel::Warning,
            "Discard edits to the current photo?",
            Some(detail),
            &[gpui::PromptButton::Cancel("Cancel".into()), gpui::PromptButton::Other("Discard".into())],
            cx,
        );
        cx.spawn(async move |this, cx| {
            let discard = matches!(answer.await, Ok(1));
            let _ = this.update(cx, |this, cx| {
                this.opening.prompting = false;
                if generation == this.opening.generation {
                    if !discard {
                        this.opening.prepared = None;
                        this.opening.closing_window = false;
                    } else {
                        // An answer cannot authorize discarding edits made after the prompt.
                        let now = this.editor_snapshot();
                        if state.revision == now.revision && state.draft == now.draft {
                            this.try_close(ClosePolicy::Discard, cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::{
        Edit, Field,
        clients::{Action, ClientId, Error, Grants, WaitFor, Worker, LEASE},
        operations::{Completion, Destination, Outcome},
    };

    fn photo() -> Photo {
        let pixels = image::RgbaImage::new(8, 8);
        let image = Arc::new(gpui::RenderImage::new([image::Frame::new(pixels)]));
        Photo::Jpeg(jpeg::Jpeg { image, size: [8, 8] })
    }

    #[test]
    fn replacement_waits_for_export_and_rejects_stale_opens_and_connections() {
        let app = gpui::TestAppContext::single();
        let view = app.update(|cx| cx.new(|_| Viewport::new(crate::theme::default_look())));
        let (key, attempt, early, done) = app.update(|cx| {
            view.update(cx, |v, cx| {
                v.install(photo(), cx);
                let jobs = v
                    .with_editor(cx, |host| {
                        let queue = host.register_worker(Worker::Export);
                        let file = Destination(42);
                        let key = host.connect(ClientId(1), Grants { edit: false, destinations: vec![file] });
                        let mut client = host.client(key).unwrap();
                        let id = client.run(Action::Export(file)).unwrap().operation.unwrap();
                        let early = client.wait(WaitFor::Operation(id), LEASE).unwrap();
                        let done = client.wait(WaitFor::Operation(id), LEASE * 2).unwrap();
                        let job = queue.try_recv().unwrap();
                        assert!(host.transition(|s| s.begin_write(job.attempt)));
                        (key, job.attempt, early, done)
                    })
                    .unwrap();
                v.opening.generation = 2;
                v.prepared(1, "old.jpg".into(), Ok(photo()), cx);
                assert_eq!(v.editor_snapshot().lifecycle, Lifecycle::Ready);
                v.prepared(2, "next.jpg".into(), Ok(photo()), cx);
                assert_eq!(v.editor_snapshot().lifecycle, Lifecycle::Closing);
                assert!(v.file_name().is_none());
                assert!(!v.desktop_can_edit());
                jobs
            })
        });
        app.executor().advance_clock(LEASE);
        app.run_until_parked();
        assert_eq!(early.try_recv(), Ok(Err(Error::Timeout)));
        app.update(|cx| {
            view.update(cx, |v, cx| {
                v.with_editor(cx, |host| host.transition(|s| s.complete(attempt, Completion::Written))).unwrap();
                assert_eq!(done.try_recv().unwrap().unwrap().outcome, Some(Outcome::Succeeded { revision: 0 }));
                assert_eq!(v.file_name().unwrap().as_ref(), "next.jpg");
                assert!(v.desktop_can_edit());
                assert!(matches!(v.editor.client(key), Err(Error::Disconnected)));
                v.prepared(1, "late.jpg".into(), Err(anyhow::anyhow!("obsolete")), cx);
                assert!(v.opening.error.is_none());
            })
        });
    }

    #[test]
    fn replacement_after_undo_needs_discard_and_waits_for_the_pending_save() {
        let mut app = gpui::TestAppContext::single();
        app.update(|cx| xgpui_luma::init(cx).unwrap());
        let (view, cx) = app.add_window_view(|_, _| Viewport::new(crate::theme::default_look()));
        cx.update(|window, cx| Viewport::observe_document(&view, window, cx));
        let attempt = view.update(cx, |v, cx| {
            v.install(photo(), cx);
            v.apply_edit(Edit::Set(Field::Brightness, 42), cx);
            let attempt = v
                .with_editor(cx, |host| {
                    let jobs = host.register_worker(Worker::Save);
                    let file = Destination(42);
                    let key = host.connect(ClientId(1), Grants { edit: true, destinations: vec![file] });
                    host.client(key).unwrap().run(Action::Save(file)).unwrap();
                    jobs.try_recv().unwrap().attempt
                })
                .unwrap();
            v.history(crate::editor::Direction::Undo, cx);
            assert!(!v.editor_snapshot().modified);
            v.prepared(0, "next.jpg".into(), Ok(photo()), cx);
            assert_eq!(v.editor_snapshot().lifecycle, Lifecycle::Ready);
            attempt
        });
        cx.run_until_parked();
        cx.simulate_prompt_answer("Discard");
        cx.run_until_parked();
        view.update(cx, |v, cx| {
            assert_eq!(v.editor_snapshot().lifecycle, Lifecycle::Closing);
            assert!(v.file_name().is_none());
            v.with_editor(cx, |host| {
                host.transition(|s| {
                    assert!(s.begin_write(attempt));
                    s.complete(attempt, Completion::Written)
                })
            })
            .unwrap();
            assert_eq!(v.file_name().unwrap().as_ref(), "next.jpg");
        });
    }

    #[test]
    fn cancelling_replacement_keeps_history_and_discard_installs_a_fresh_session() {
        let mut app = gpui::TestAppContext::single();
        app.update(|cx| xgpui_luma::init(cx).unwrap());
        let (view, cx) = app.add_window_view(|_, _| Viewport::new(crate::theme::default_look()));
        cx.update(|window, cx| Viewport::observe_document(&view, window, cx));
        let before = view.update(cx, |v, cx| {
            v.install(photo(), cx);
            v.apply_edit(Edit::Set(Field::Brightness, 42), cx);
            v.prepared(0, "cancel.jpg".into(), Ok(photo()), cx);
            v.editor_snapshot()
        });
        cx.run_until_parked();
        cx.simulate_prompt_answer("Cancel");
        cx.run_until_parked();
        view.update(cx, |v, cx| {
            assert_eq!(v.editor_snapshot(), before);
            assert!(before.modified);
            v.opening.generation += 1;
            v.prepared(1, "next.jpg".into(), Ok(photo()), cx);
        });
        cx.run_until_parked();
        cx.simulate_prompt_answer("Discard");
        cx.run_until_parked();
        view.update(cx, |v, _| {
            assert_eq!(v.file_name().unwrap().as_ref(), "next.jpg");
            let state = v.editor_snapshot();
            assert_eq!(state.revision, 0);
            assert!(!state.modified && state.undo.is_none());
            assert_eq!(state.basic().brightness, 0);
        });
    }
}
