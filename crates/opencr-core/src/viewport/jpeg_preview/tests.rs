use super::*;
use image::{Frame, Rgba, RgbaImage};

#[test]
fn levels_preserves_one_pixel_detail_on_a_retina_viewport() {
    let mut levels = Levels::default();
    levels.move_to(crate::engine::levels::Handle::Shadows, 0.32);
    let request = Request {
        layers: Default::default(),
        mask: None,
        preview: false,
        levels,
        grayscale: true,
        clipping: false,
        photo: gpui::ImageId(1),
        camera: Camera { center: [2048., 2.], zoom: 1. },
        extent: [4096, 4],
        zones: Zones::default(),
    };
    let photo = RgbaImage::from_fn(4096, 4, |x, _| {
        let v = if x % 2 == 0 { 64 } else { 192 };
        Rgba([v, v, v, 255])
    });
    let frame = request.render(&photo, request.extent, &mut None, &Mips::default());
    assert_eq!(frame.dimensions(), photo.dimensions());
    let table = levels.table();
    for (src, dst) in photo.pixels().zip(frame.pixels()) {
        assert_eq!(dst[0], table[src[0] as usize]);
    }
}

#[test]
fn jpeg_zoom_keeps_adjusted_pixels_until_the_new_frame_arrives() {
    use gpui::AppContext;
    use crate::viewport::{Photo, jpeg::Jpeg};
    let app = gpui::TestAppContext::single();
    let view = app.update(|cx| cx.new(|_| Viewport::new(crate::theme::default_look()).with_monochrome_default()));
    app.update(|cx| {
        view.update(cx, |v, cx| {
            v.update_view(|view| view.extent = [32, 32]);
            let pixels = RgbaImage::from_pixel(32, 32, Rgba([128, 128, 128, 255]));
            let image = Arc::new(RenderImage::new([Frame::new(pixels)]));
            v.install(Photo::Jpeg(Jpeg { image, size: [32, 32] }), cx);
            let mut levels = Levels::default();
            levels.move_to(crate::engine::levels::Handle::Black, 0.4);
            v.set_levels(levels, cx);
        })
    });
    app.run_until_parked();
    app.update(|cx| {
        view.update(cx, |v, cx| {
            assert!(v.jpeg_preview.frame.is_some());
            let bounds = gpui::Bounds::new(Default::default(), gpui::size(gpui::px(32.), gpui::px(32.)));
            v.scale = 1.;
            v.update_view(|view| view.camera.zoom *= 1.02);
            v.render_frame(cx);
            let (target, _) = v.jpeg_overlay(bounds).expect("zoom exposed the neutral image");
            assert_eq!(target.center(), bounds.center());
            assert_eq!(target.size.width, gpui::px(32. * 1.02));
            v.update_view(|view| view.camera.zoom /= 2.);
            v.render_frame(cx);
            let (target, _) = v.jpeg_overlay(bounds).unwrap();
            assert_eq!(target.size.width, gpui::px(32. * 0.51));
            let cover = v.jpeg_preview.overview().unwrap();
            assert_eq!(cover.as_bytes(0).unwrap()[0], v.levels().table()[128]);
        })
    });
    app.run_until_parked();
    app.update(|cx| {
        view.update(cx, |v, cx| {
            assert!(v.jpeg_preview.frame.is_some());
            v.set_levels(Levels::default(), cx);
            assert!(v.jpeg_preview.frame.is_none());
            assert!(v.jpeg_preview.overview().is_none());
        })
    });
}

#[test]
fn jpeg_stripes_follow_selected_tones_and_camera_without_marking_the_surround() {
    let mut zones = Zones::default();
    zones.toggle(4);
    zones.toggle(6);
    let mut request = Request {
        layers: Default::default(),
        mask: None,
        preview: false,
        levels: Levels::default(),
        grayscale: true,
        clipping: false,
        photo: gpui::ImageId(1),
        camera: Camera { center: [18.0, 6.0], zoom: 1.0 },
        extent: [60, 12],
        zones,
    };
    let mut photo = RgbaImage::new(36, 12);
    for (x, _, pixel) in photo.enumerate_pixels_mut() {
        let v = [102, 128, 153][x as usize / 12];
        *pixel = Rgba([v, v, v, 255]);
    }
    let mask = request.render(&photo, [36, 12], &mut None, &Mips::default());
    let marked = |x, y| mask.get_pixel(x, y)[3] > 0;
    assert!(!marked(0, 0) && !marked(48, 0));
    assert!(marked(12, 0) && marked(36, 0) && !marked(24, 0));
    assert!(marked(23, 1) && !marked(23, 0));
    // Lifting the black point clips the first patch and moves it out of zone 4.
    request.levels.move_to(crate::engine::levels::Handle::Black, 0.45);
    let edited = request.render(&photo, [36, 12], &mut None, &Mips::default());
    assert_eq!(edited.get_pixel(12, 0).0, [0, 0, 0, 255]);
    assert_eq!(edited.get_pixel(0, 0)[3], 0);
    assert_eq!(edited.get_pixel(25, 0)[0], request.levels.table()[128]);
    request.levels = Levels::default();
    request.camera.zoom = 6.0;
    assert!(request.render(&photo, [36, 12], &mut None, &Mips::default()).pixels().all(|p| p[3] == 0));
}

#[test]
fn preview_reprojection_and_tone_reuse_have_distinct_requirements() {
    let mut levels = Levels::default();
    levels.move_to(crate::engine::levels::Handle::Black, 0.1);
    let original = Request {
        layers: Default::default(),
        mask: None,
        preview: false,
        levels,
        grayscale: true,
        clipping: false,
        photo: gpui::ImageId(1),
        camera: Camera { center: [20., 10.], zoom: 1. },
        extent: [40, 20],
        zones: Zones::default(),
    };
    let mut edited = original;
    edited.levels.move_to(crate::engine::levels::Handle::White, 0.8);
    assert!(edited.same_samples(original) && edited.can_display(original));
    edited.zones.toggle(4);
    assert!(edited.same_samples(original) && !edited.can_display(original));
    let zoomed = Request { camera: Camera { zoom: 2., ..original.camera }, ..original };
    assert!(!zoomed.same_samples(original) && zoomed.can_display(original));
    for next in [
        Request { photo: gpui::ImageId(2), ..original },
        Request { grayscale: false, ..original },
        Request { levels: Levels::default(), ..original },
    ] {
        assert!(!next.same_samples(original) && !next.can_display(original));
    }
}

#[test]
fn clipping_marks_only_display_endpoints_and_overrides_stripes() {
    use crate::engine::levels::Handle;
    let photo: Vec<u8> = [0, 1, 128, 254, 255].into_iter().flat_map(|v| [v, v, v, 255]).collect();
    let mut request = Request {
        layers: Default::default(),
        mask: None,
        preview: false,
        levels: Levels::default(),
        grayscale: true,
        clipping: true,
        photo: gpui::ImageId(1),
        camera: Camera { center: [2.5, 0.5], zoom: 1. },
        extent: [5, 1],
        zones: Zones::default(),
    };
    request.zones.toggle(0);
    let mut cache = None;
    let mips = Mips::default();
    let render = |req: Request, cache: &mut Option<_>| {
        req.render(&photo, [5, 1], cache, &mips).pixels().map(|p| p.0).collect::<Vec<_>>()
    };
    let blue = [255, 0, 0, 255];
    let red = [0, 0, 255, 255];
    assert_eq!(render(request, &mut cache), [blue, [0; 4], [0; 4], [0; 4], red]);
    request.levels = request
        .levels
        .with_basic(crate::engine::levels::BasicAdjustments { brightness: 50, ..Default::default() });
    let bright = render(request, &mut cache);
    assert_eq!(bright[3], red, "brightness should clip the near-white sample");
    assert_ne!(bright[2], red);
    request.levels = Levels::default();
    request.levels.move_to(Handle::Black, 0.1);
    request.levels.move_to(Handle::White, 0.9);
    let edited = render(request, &mut cache);
    assert_eq!(edited, [blue, blue, [128, 128, 128, 255], red, red]);
    let cover = mips.overview(&photo, [5, 1], request);
    assert_eq!(cover.pixels().map(|p| p.0).collect::<Vec<_>>(), edited);
    request.extent = [7, 1];
    let wide = render(request, &mut None);
    assert_eq!((wide[0], wide[6]), ([0; 4], [0; 4]));
}

#[test]
fn linear_mask_matches_jpeg_histogram_and_reuses_samples() {
    use crate::engine::{gradient::GradientMask, histogram::Histogram};
    let photo = RgbaImage::from_pixel(1, 4, Rgba([100, 100, 100, 255]));
    let mut request = Request {
        layers: Default::default(),
        mask: Some(GradientMask { exposure: 1., ..Default::default() }),
        preview: false,
        levels: Levels::default(),
        grayscale: true,
        clipping: false,
        photo: gpui::ImageId(1),
        camera: Camera { center: [0.5, 2.], zoom: 1. },
        extent: [1, 4],
        zones: Zones::default(),
    };
    let mut cache = None;
    let edited = request.render(&photo, [1, 4], &mut cache, &Mips::default());
    let values: Vec<_> = edited.pixels().map(|p| p[0]).collect();
    assert_eq!(values[3], 100);
    assert!(values.windows(2).all(|p| p[0] > p[1]));
    let counts = Histogram::sample_bgra(&photo, true, 1, request.layers.ramps(request.mask, [1, 4]));
    for v in values {
        assert_eq!(counts.channels[3][v as usize], 1);
    }
    request.preview = true;
    let preview = request.render(&photo, [1, 4], &mut cache, &Mips::default());
    let top = preview.get_pixel(0, 0);
    assert!(top[2] > top[1]);
    assert_eq!(preview.get_pixel(0, 3), edited.get_pixel(0, 3));
    request.preview = false;
    let mut bottom = request.mask.unwrap();
    bottom.invert();
    request.layers.parked[1] = Some(bottom);
    let combined = request.render(&photo, [1, 4], &mut cache, &Mips::default());
    assert_eq!(combined.get_pixel(0, 0), edited.get_pixel(0, 0));
    assert_eq!(combined.get_pixel(0, 3), edited.get_pixel(0, 0));
    request.layers.parked[0] = request.mask.take();
    request.layers.selected = 2;
    request.mask = Some(Default::default());
    assert_eq!(combined, request.render(&photo, [1, 4], &mut cache, &Mips::default()));
    let counts = Histogram::sample_bgra(&photo, true, 1, request.layers.ramps(request.mask, [1, 4]));
    assert_eq!(counts.channels[3][100], 0);
}

#[test]
fn radial_mask_tracks_jpeg_pixels_across_zoom_and_inversion() {
    use crate::engine::gradient::{GradientMask, Shape, Ellipse};
    let photo = RgbaImage::from_pixel(9, 9, Rgba([100, 100, 100, 255]));
    let mut request = Request {
        layers: Default::default(),
        mask: Some(GradientMask {
            shape: Shape::Radial(Ellipse::default()),
            inverted: false,
            exposure: 1.,
            ..Default::default()
        }),
        preview: false,
        levels: Levels::default(),
        grayscale: true,
        clipping: false,
        photo: gpui::ImageId(1),
        camera: Camera { center: [4.5, 4.5], zoom: 1. },
        extent: [9, 9],
        zones: Zones::default(),
    };
    let render = |r: Request| r.render(&photo, [9, 9], &mut None, &Mips::default());
    let edited = render(request);
    assert!(edited.get_pixel(4, 4)[0] > 100);
    assert_eq!(edited.get_pixel(7, 4)[0], 100);
    request.camera.zoom = 2.;
    assert!(render(request).get_pixel(7, 4)[0] > 100);
    request.mask.as_mut().unwrap().invert();
    let inverted = render(request);
    assert_eq!(inverted.get_pixel(4, 4)[0], 100);
    assert!(inverted.get_pixel(0, 0)[0] > 100);
}

#[test]
fn masked_brightness_survives_hiding_the_jpeg_overlay_and_matches_histogram() {
    use gpui::AppContext;
    use crate::{
        engine::gradient::GradientMask,
        editor::{Edit, Field},
        viewport::{Photo, jpeg::Jpeg},
    };
    let app = gpui::TestAppContext::single();
    let view = app.update(|cx| cx.new(|_| Viewport::new(crate::theme::default_look()).with_monochrome_default()));
    app.update(|cx| {
        view.update(cx, |v, cx| {
            v.update_view(|view| view.extent = [8, 8]);
            let pixels = RgbaImage::from_pixel(8, 8, Rgba([100, 100, 100, 255]));
            let image = Arc::new(RenderImage::new([Frame::new(pixels)]));
            v.install(Photo::Jpeg(Jpeg { image, size: [8, 8] }), cx);
            v.update_view(|view| view.camera = Camera { center: [4., 4.], zoom: 1. });
            v.set_gradient_mask(Some(GradientMask::default()), cx);
            v.edit_gradient(true, cx);
            v.edit_basic(Edit::Set(Field::Brightness, 50), cx);
            v.edit_gradient(false, cx);
        })
    });
    app.run_until_parked();
    app.update(|cx| {
        let v = view.read(cx);
        let frame = v.jpeg_preview.frame.as_ref().unwrap();
        let bytes = frame.overlay.as_bytes(0).unwrap();
        let gray = |y: usize| bytes[y * 8 * 4];
        assert_eq!(gray(7), 100);
        assert!(gray(0) > gray(4) && gray(4) > gray(7));
        assert_eq!(frame.overview.as_ref().unwrap().as_bytes(0).unwrap(), bytes);
        let mut counts = [0; 256];
        for p in bytes.chunks_exact(4) {
            counts[p[0] as usize] += 1;
        }
        assert_eq!(v.histogram().unwrap().channels[3], counts);
    });
}

#[test]
fn cancellation_immediately_removes_rendered_draft_and_rejects_its_late_replacement() {
    use crate::editor::{Edit, Field, Tool, Update, operations::Status};
    use crate::viewport::{Photo, jpeg::Jpeg};
    use gpui::AppContext;
    let app = gpui::TestAppContext::single();
    let view = app.update(|cx| cx.new(|_| Viewport::new(crate::theme::default_look()).with_monochrome_default()));
    let tool = Tool::Basic(Field::Brightness);
    app.update(|cx| {
        view.update(cx, |v, cx| {
            v.update_view(|view| view.extent = [8, 8]);
            let frame = Frame::new(RgbaImage::from_pixel(8, 8, Rgba([128, 128, 128, 255])));
            let image = Arc::new(RenderImage::new([frame]));
            v.install(Photo::Jpeg(Jpeg { image, size: [8, 8] }), cx);
            v.edit_basic(Edit::Set(Field::Brightness, 10), cx);
            v.begin_edit(tool, cx);
            v.update_edit(tool, Update::Value(40), cx);
        })
    });
    app.run_until_parked();
    app.update(|cx| {
        view.update(cx, |v, cx| {
            assert_eq!(v.jpeg_preview.frame.as_ref().unwrap().request.levels.basic().brightness, 40);
            v.update_edit(tool, Update::Value(80), cx);
            let late = v.preview_operation().unwrap();
            assert_eq!(late.status, Status::Running);
            v.cancel_edit(cx);
            assert!(v.jpeg_preview.frame.is_none(), "a cancelled draft remained on screen");
            assert_eq!(v.editor.session().operation(late.id).unwrap().status, Status::Finished(Outcome::Superseded));
        })
    });
    app.run_until_parked();
    app.update(|cx| {
        let v = view.read(cx);
        let op = v.preview_operation().unwrap();
        assert_eq!(op.input.draft, None);
        assert_eq!(op.status, Status::Finished(Outcome::Succeeded { revision: 1 }));
        assert_eq!(v.jpeg_preview.frame.as_ref().unwrap().request.levels.basic().brightness, 10);
    });
}

#[test]
fn edit_and_undo_in_one_client_visit_replace_the_superseded_preview() {
    use crate::editor::{
        Direction, Edit, Field, Target,
        operations::Status,
        clients::{Action, ClientId, Grants},
    };
    use crate::viewport::{Photo, jpeg::Jpeg};
    use gpui::AppContext;
    let app = gpui::TestAppContext::single();
    let view = app.update(|cx| cx.new(|_| Viewport::new(crate::theme::default_look()).with_monochrome_default()));
    app.update(|cx| {
        view.update(cx, |v, cx| {
            v.update_view(|view| view.extent = [8, 8]);
            let frame = Frame::new(RgbaImage::from_pixel(8, 8, Rgba([128, 128, 128, 255])));
            v.install(Photo::Jpeg(Jpeg { image: Arc::new(RenderImage::new([frame])), size: [8, 8] }), cx);
            v.edit_basic(Edit::Set(Field::Brightness, 10), cx);
            assert!(v.jpeg_preview.task.is_some());
            v.with_editor(cx, |h| {
                let key = h.connect(ClientId(1), Grants { edit: true, ..Default::default() });
                let mut c = h.client(key).unwrap();
                c.run(Action::Batch { target: Target::Photo, edits: vec![Edit::Set(Field::Brightness, 20)] })
                    .unwrap();
                c.run(Action::History(Direction::Undo)).unwrap();
            })
            .unwrap();
        })
    });
    app.run_until_parked();
    app.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.levels().basic().brightness, 10);
        assert_eq!(v.preview_operation().unwrap().status, Status::Finished(Outcome::Succeeded { revision: 3 }));
        assert_eq!(v.jpeg_preview.frame.as_ref().unwrap().request.levels.basic().brightness, 10);
    });
}
