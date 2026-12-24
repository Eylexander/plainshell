use gpui_kit::{
    AppContext, Bounds, TestAppContext, WindowBounds, WindowOptions, point, px, test::TestWindowExt,
};
use termirust::{MIN_WINDOW_SIZE, workspace::Workspace};

#[gpui_kit::test]
async fn shows_empty_state_at_minimum_size(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let window_bounds = Bounds::new(point(px(0.), px(0.)), MIN_WINDOW_SIZE);
    let (window, _) = cx
        .update(|cx| {
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(window_bounds)),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |_, cx| cx.new(|_| Workspace::new()))
        })
        .await
        .expect("open test window");

    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let empty = window
            .try_find("hosts-empty")
            .expect("the empty state is shown");
        assert!(empty.visible());
        assert_eq!(empty.label(), Some("No hosts yet"));
        assert!(window_bounds.contains(&empty.bounds().origin));
        assert!(window_bounds.contains(&empty.bounds().bottom_right()));
    })
    .unwrap();
}
