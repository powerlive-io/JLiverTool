//! Emoji playback also runs when the overlay window is not focused.

use gpui::*;
use std::sync::LazyLock;
use web_time::{Duration, Instant};

static PLAYBACK_START: LazyLock<Instant> = LazyLock::new(Instant::now);

/// Return the current frame and the time left before the pixels change.
fn frame_at(
    delays: impl Iterator<Item = Duration> + Clone,
    elapsed: Duration,
) -> Option<(usize, Duration)> {
    let delays = delays.map(|delay| delay.max(Duration::from_millis(10)));
    let total: Duration = delays.clone().sum();
    let mut position = elapsed.as_nanos().checked_rem(total.as_nanos())?;
    for (index, delay) in delays.enumerate() {
        if position < delay.as_nanos() {
            // An image::Delay stores its numerator in u32 milliseconds.
            return Some((index, delay - Duration::from_nanos(position as u64)));
        }
        position -= delay.as_nanos();
    }
    unreachable!("position is inside the cycle")
}

pub(super) fn emoji_image(url: String, side: f32, row_id: usize) -> impl IntoElement {
    let resource = Resource::Uri(url.into());
    canvas(
        move |_, window, cx| window.use_asset::<ImgResourceLoader>(&resource, cx),
        move |bounds, image, window, cx| {
            let Some(Ok(image)) = image else { return };
            paint_emoji(bounds, image, PLAYBACK_START.elapsed(), row_id, window, cx);
        },
    )
    .size(px(side))
    .flex_shrink_0()
}

fn paint_emoji(
    bounds: Bounds<Pixels>,
    image: std::sync::Arc<RenderImage>,
    elapsed: Duration,
    row_id: usize,
    window: &mut Window,
    cx: &mut App,
) -> Option<usize> {
    if image.frame_count() == 0 || !bounds.intersects(&window.content_mask().bounds) {
        return None;
    }
    let mut frame = 0;
    if image.frame_count() > 1 && !cx.reduce_motion() {
        let delays = (0..image.frame_count()).map(|index| Duration::from(image.delay(index)));
        let (index, remaining) = frame_at(delays, elapsed)?;
        frame = index;
        // Key the timer to the *painted* row: an unrelated redraw doesn't
        // enqueue another wakeup, and scrolling it away drops the task.
        let wake = window.with_id(("emoji", row_id), |window| {
            window.use_keyed_state(("emoji-wake", image.id.0), cx, |_, _| None::<Task<()>>)
        });
        if wake.read(cx).is_none() {
            wake.update(cx, |pending, cx| {
                let delay = cx.background_executor().timer(remaining);
                *pending = Some(cx.spawn(async move |state, cx| {
                    delay.await;
                    let _ = state.update(cx, |pending, cx| {
                        *pending = None;
                        cx.notify();
                    });
                }));
            });
        }
    }
    let image_bounds = ObjectFit::Contain.get_bounds(bounds, image.size(frame));
    if let Err(error) = window.paint_image(
        bounds,
        image_bounds,
        Corners::default(),
        image,
        frame,
        false,
    ) {
        tracing::debug!(%error, "Failed to paint danmu emoji");
    }
    Some(frame)
}

#[cfg(test)]
mod tests {
    use super::{frame_at, paint_emoji};
    use core::prelude::v1::test;
    use gpui::{prelude::*, *};
    use std::time::Duration;
    use std::{cell::Cell, rc::Rc, sync::Arc};

    #[test]
    fn playback_keeps_frame_delays_and_loops() {
        let delays = [Duration::from_millis(30), Duration::from_millis(70)];
        for (elapsed, frame, left) in [
            (0, 0, 30),
            (29, 0, 1),
            (30, 1, 70),
            (99, 1, 1),
            (100, 0, 30),
            (130, 1, 70),
        ] {
            assert_eq!(
                frame_at(delays.into_iter(), Duration::from_millis(elapsed)),
                Some((frame, Duration::from_millis(left)))
            );
        }
    }

    #[test]
    fn playback_handles_empty_and_zero_delay_images() {
        assert_eq!(frame_at([].into_iter(), Duration::from_secs(1)), None);
        assert_eq!(
            frame_at([Duration::ZERO; 2].into_iter(), Duration::from_millis(10)),
            Some((1, Duration::from_millis(10)))
        );
    }

    #[gpui::test]
    fn redraws_only_at_frame_boundaries_and_stops_with_reduced_motion(cx: &mut TestAppContext) {
        struct Row {
            image: Arc<RenderImage>,
            start: web_time::Instant,
            painted: Rc<Cell<(usize, usize)>>,
        }
        impl Render for Row {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let (image, start, painted) =
                    (self.image.clone(), self.start, self.painted.clone());
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, cx| {
                        let elapsed = cx.background_executor().now() - start;
                        let frame = paint_emoji(bounds, image, elapsed, 0, window, cx).unwrap();
                        painted.set((painted.get().0 + 1, frame));
                    },
                )
                .size(px(20.))
            }
        }
        let frame = image::Frame::from_parts(
            image::RgbaImage::new(2, 2),
            0,
            0,
            image::Delay::from_numer_denom_ms(100, 1),
        );
        let painted = Rc::new(Cell::new((0, 0)));
        let (row, w) = cx.add_window_view(|_, cx| Row {
            image: Arc::new(RenderImage::new(vec![frame.clone(), frame])),
            start: cx.background_executor().now(),
            painted: painted.clone(),
        });
        w.deactivate_window();
        w.run_until_parked();
        let count = painted.get().0;
        assert!(count > 0);
        w.dispatcher.advance_clock(Duration::from_millis(99));
        w.run_until_parked();
        assert_eq!(painted.get(), (count, 0));
        w.dispatcher.advance_clock(Duration::from_millis(1));
        w.run_until_parked();
        assert_eq!(painted.get(), (count + 1, 1));
        w.dispatcher.advance_clock(Duration::from_millis(100));
        w.run_until_parked();
        assert_eq!(painted.get(), (count + 2, 0));

        // A mobile reset can reuse the row ID for a faster animation while
        // the old image still has 100 ms left on its timer.
        row.update(w, |row, cx| {
            let fast = image::Frame::from_parts(
                image::RgbaImage::new(2, 2),
                0,
                0,
                image::Delay::from_numer_denom_ms(20, 1),
            );
            row.image = Arc::new(RenderImage::new(vec![fast.clone(), fast]));
            row.start = cx.background_executor().now();
            cx.notify();
        });
        w.run_until_parked();
        let count = painted.get().0;
        w.dispatcher.advance_clock(Duration::from_millis(20));
        w.run_until_parked();
        assert_eq!(painted.get(), (count + 1, 1));

        w.update(|_, cx| cx.set_reduce_motion(true));
        row.update(w, |_, cx| cx.notify());
        w.run_until_parked();
        let resting = painted.get();
        w.dispatcher.advance_clock(Duration::from_secs(1));
        w.run_until_parked();
        assert_eq!(painted.get(), resting);
    }

    #[gpui::test]
    fn unfocused_emoji_advances_and_keeps_its_size_in_a_narrow_flex_row(cx: &mut TestAppContext) {
        let window = cx.add_empty_window();
        window.deactivate_window();
        let frame = image::Frame::from_parts(
            image::RgbaImage::from_pixel(2, 2, image::Rgba([0, 0, 0, 255])),
            0,
            0,
            image::Delay::from_numer_denom_ms(30, 1),
        );
        let image = Arc::new(RenderImage::new(vec![frame.clone(), frame]));
        let painted = Rc::new(Cell::new(None));
        let observed = painted.clone();
        struct TestEmoji {
            image: Arc<RenderImage>,
            observed: Rc<Cell<Option<usize>>>,
        }
        impl Render for TestEmoji {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let image = self.image.clone();
                let observed = self.observed.clone();
                div()
                    .flex()
                    .w(px(25.))
                    .child(div().w(px(20.)))
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, _, window, cx| {
                                assert!(!window.is_window_active());
                                assert_eq!(bounds.size, size(px(20.), px(20.)));
                                observed.set(paint_emoji(
                                    bounds,
                                    image,
                                    Duration::from_millis(30),
                                    0,
                                    window,
                                    cx,
                                ));
                            },
                        )
                        .size(px(20.))
                        .flex_shrink_0(),
                    )
                    .into_any_element()
            }
        }
        window.draw(point(px(0.), px(0.)), size(px(100.), px(30.)), |_, cx| {
            cx.new(|_| TestEmoji { image, observed }).into_any_element()
        });
        assert_eq!(painted.get(), Some(1));
    }
}
