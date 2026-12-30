use super::*;

fn bar(app: &App, id: u16, horizontal: bool) -> Option<Bar> {
    paint::with_view(|view| {
        let ctrl = view.controls.iter().find(|ctrl| ctrl.id == id).unwrap();
        let (key, rect) = lanes(ctrl, view.dpi)
            .find(|(k, _)| k.horizontal == horizontal)
            .unwrap();
        let mut client = RECT::default();
        let mut region = RECT::default();
        unsafe {
            assert_ne!(GetClientRect(app.control(id), &mut client), 0);
            assert_eq!(GetWindowRgnBox(app.control(id), &mut region), SIMPLEREGION);
        }
        assert_eq!((client.right, client.bottom), (region.right, region.bottom));
        Bar::read(app.hwnd, key, rect, view.dpi)
    })
}

fn mouse(app: &App, b: &Bar, msg: u32, at: i32) {
    let r = b.rect;
    let (x, y) = if b.key.horizontal {
        (r.left + at, (r.top + r.bottom) / 2)
    } else {
        ((r.left + r.right) / 2, r.top + at)
    };
    unsafe {
        SendMessageW(app.hwnd, msg, 0, ((y << 16) | x) as isize);
    }
}

fn drag_to_end(app: &App, b: &Bar) {
    mouse(app, b, WM_LBUTTONDOWN, b.start + 5);
    mouse(app, b, WM_MOUSEMOVE, b.travel + 5);
    mouse(app, b, WM_LBUTTONUP, b.travel + 5);
    assert!(DRAG.get().is_none());
    mouse(app, b, WM_MOUSELEAVE, 0);
    assert!(HOT.get().is_none());
    let end = bar(app, b.key.id, b.key.horizontal).unwrap();
    assert_eq!(end.pos, b.max);
    assert_eq!(end.start, b.travel);
}

pub(in crate::ui) fn exercise(app: &mut App) -> Result<()> {
    assert!(bar(app, LOG_LIST, false).is_none());
    app.set(LOG_DETAIL, &"proxy_set_header Host $host;\n".repeat(80));
    drag_to_end(app, &bar(app, LOG_DETAIL, false).unwrap());
    app.page = Page::Config;
    let mut fixture = String::from("http {\n");
    for (index, name) in [
        "本地开发",
        "静态资源",
        "后台管理",
        "订单服务",
        "文档中心",
        "消息服务",
    ]
    .into_iter()
    .cycle()
    .take(24)
    .enumerate()
    {
        fixture.push_str(&format!(
            "server {{\n    # {name}\n    listen {};\n    server_name dev-{:02}.example.test;\n",
            8080 + index,
            index + 1
        ));
        for n in 0..(index % 4 + 1) {
            fixture.push_str(&format!("    location /v{n} {{ return 204; }}\n"));
        }
        fixture.push_str("}\n");
    }
    fixture.push('}');
    app.doc = Some(Arc::new(Document::parse(fixture)?));
    app.render();
    app.filter();
    app.render();
    let list = bar(app, SERVERS, false).unwrap();
    paint::snapshot(app, "list");
    mouse(app, &list, WM_LBUTTONDOWN, 5);
    mouse(app, &list, WM_CANCELMODE, 5);
    assert!(DRAG.get().is_none());
    assert!(unsafe { GetCapture() }.is_null());
    mouse(app, &list, WM_LBUTTONDOWN, list.length + 8);
    assert_eq!(app.send(SERVERS, LB_GETTOPINDEX, 0, 0), list.page as isize);
    drag_to_end(app, &bar(app, SERVERS, false).unwrap());
    assert_eq!(app.selected(SERVERS), Some(0));
    app.send(SERVERS, WM_KEYDOWN, VK_END.into(), 0);
    assert_eq!(app.selected(SERVERS), Some(23));
    app.send(SERVERS, WM_KEYDOWN, VK_HOME.into(), 0);
    assert_eq!(bar(app, SERVERS, false).unwrap().pos, 0);
    app.editor(EDIT)?;
    assert!(bar(app, CODE, false).is_none());
    assert!(bar(app, CODE, true).is_none());
    let mut sample = String::from(
        "server {\n    # 本地开发\n    listen 8080;\n    server_name dev.example.test;\n\n    root C:/nginx/html;\n    index index.html;\n",
    );
    for (i, route) in [
        "api", "assets", "auth", "users", "billing", "orders", "reports", "events",
    ]
    .into_iter()
    .enumerate()
    {
        sample.push_str(&format!("\n    location /{route}/ {{\n        proxy_pass http://127.0.0.1:{}/;\n        proxy_set_header Host $host;\n        proxy_set_header X-Real-IP $remote_addr;\n        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;\n    }}\n", 3000 + i));
    }
    sample.push_str("\n    gzip_types text/plain text/css application/javascript application/json application/xml image/svg+xml application/rss+xml application/atom+xml;\n}");
    app.set(CODE, &sample);
    let v = bar(app, CODE, false).unwrap();
    let h = bar(app, CODE, true).unwrap();
    paint::snapshot(app, "scroll");
    mouse(app, &v, WM_MOUSEMOVE, 10);
    assert!(HOT.get() == Some(v.key));
    paint::snapshot(app, "hover");
    app.settings.theme = "dark".into();
    app.render();
    paint::snapshot(app, "scroll-dark");
    let mut gutter = POINT {
        x: h.rect.left - 20,
        y: v.rect.top + 20,
    };
    unsafe {
        ValidateRect(app.hwnd, null());
        ClientToScreen(app.hwnd, &mut gutter);
        let lp = ((gutter.y << 16) | (gutter.x & 0xffff)) as isize;
        SendMessageW(app.hwnd, WM_MOUSEWHEEL, (-120i32 << 16) as usize, lp);
        let mut dirty = RECT::default();
        assert_ne!(GetUpdateRect(app.hwnd, &mut dirty, 0), 0);
        assert!(dirty.left < h.rect.left && dirty.right >= v.rect.right);
        assert!(dirty.top >= v.rect.top && dirty.bottom <= h.rect.bottom);
        UpdateWindow(app.hwnd);
        assert_eq!(GetUpdateRect(app.hwnd, &mut dirty, 0), 0);
    }
    assert!(app.send(CODE, EM_GETFIRSTVISIBLELINE, 0, 0) > 0);
    let moved = bar(app, CODE, false).unwrap();
    mouse(app, &moved, WM_LBUTTONDOWN, moved.start + 5);
    mouse(app, &moved, WM_MOUSEMOVE, moved.travel / 2 + 5);
    paint::snapshot(app, "drag");
    mouse(app, &moved, WM_LBUTTONUP, moved.travel / 2 + 5);
    assert!(
        app.send(CODE, EM_GETFIRSTVISIBLELINE, 0, 0)
            .abs_diff((v.max / 2) as isize)
            <= 1
    );
    app.send(CODE, WM_MOUSEWHEEL, (-120i32 << 16) as usize | 4, 0);
    assert!(bar(app, CODE, true).unwrap().pos > 0);
    drag_to_end(app, &bar(app, CODE, true).unwrap());
    drag_to_end(app, &bar(app, CODE, false).unwrap());
    assert_eq!(app.send(CODE, EM_GETFIRSTVISIBLELINE, 0, 0), v.max as isize);
    let resize = |app: &mut App, width, height| {
        unsafe {
            let ok = SetWindowPos(
                app.hwnd,
                null_mut(),
                0,
                0,
                width,
                height,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
            assert_ne!(ok, 0);
            let mut r = RECT::default();
            assert_ne!(GetWindowRect(app.hwnd, &mut r), 0);
            assert_eq!((r.right - r.left, r.bottom - r.top), (width, height));
        }
        app.render();
        // This test has no message loop. Paint the resized edit before reading its range.
        unsafe { UpdateWindow(app.control(CODE)) };
    };
    resize(app, 1380, 840);
    assert!(bar(app, CODE, false).unwrap().length > v.length);
    if let Some(wide) = bar(app, CODE, true) {
        assert!(wide.page > h.page, "page {} -> {}", h.page, wide.page);
        assert!(wide.max < h.max, "range {} -> {}", h.max, wide.max);
        wide.seek(0);
        let left = bar(app, CODE, true).unwrap();
        assert_eq!(left.pos, 0);
        drag_to_end(app, &left);
    }
    resize(app, 1100, 692);
    assert_eq!(bar(app, CODE, false).unwrap().travel, v.travel);
    assert_eq!(bar(app, CODE, true).unwrap().travel, h.travel);
    app.set(CODE, &"x\n".repeat(70_000));
    let long = bar(app, CODE, false).unwrap();
    assert!(long.max > i32::from(u16::MAX));
    drag_to_end(app, &long);
    app.set(CODE, "server {}");
    assert!(bar(app, CODE, false).is_none());
    assert!(bar(app, CODE, true).is_none());
    Ok(())
}
