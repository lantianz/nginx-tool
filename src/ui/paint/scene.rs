//! One CPUI scene per window. Native child windows keep keyboard focus, IME and selection.
use super::*;
use cpui::{
    Color, ColorStop, FillRule, Font, FontWeight, GradientShape, IconName, LineJoin, Motion,
    Offscreen, Painter, Path, Rect, Sizing, StrokeStyle, Style, Theme, Ui,
};
use std::cell::Cell;

pub(in crate::ui) const FRAME_TIMER: usize = 4;

#[derive(Default, Clone, Copy, PartialEq)]
struct Interaction {
    hot: u16,
    pressed: u16,
    focused: u16,
}

struct Scene {
    view: Rc<View>,
    interaction: Interaction,
    moving: Vec<u16>,
    title_moving: bool,
    chart_moving: Option<RECT>,
}

struct Frame {
    scene: Scene,
    context: cpui::Context,
    target: Offscreen,
    width: i32,
    height: i32,
    dirty: bool,
}

thread_local! {
    static FRAME: RefCell<Option<Frame>> = const { RefCell::new(None) };
    static MODAL_FRAME: RefCell<Option<Frame>> = const { RefCell::new(None) };
    static INTERACTION: Cell<Interaction> = Cell::default();
}

fn frame_for(hwnd: HWND) -> &'static std::thread::LocalKey<RefCell<Option<Frame>>> {
    if DIALOG.with_borrow(|d| d.as_ref().is_some_and(|(h, _)| *h == hwnd)) {
        &MODAL_FRAME
    } else {
        &FRAME
    }
}

pub(in crate::ui) fn hover(parent: HWND, child: HWND) {
    let hot = if child.is_null() {
        0
    } else {
        (unsafe { GetDlgCtrlID(child) }) as u16
    };
    let mut state = INTERACTION.get();
    if hot == state.hot {
        return;
    }
    let old = state.hot;
    state.hot = hot;
    INTERACTION.set(state);
    if !child.is_null() {
        unsafe {
            TrackMouseEvent(&mut TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: child,
                ..Default::default()
            });
        }
    }
    for id in [old, hot] {
        if id != 0 {
            let button = unsafe { GetDlgItem(parent, id.into()) };
            if !button.is_null() {
                unsafe { InvalidateRect(button, null(), 0) };
            }
        }
    }
}

pub(in crate::ui) fn leave(parent: HWND, child: HWND) {
    // A delayed WM_MOUSELEAVE from the previous button must not clear the next one.
    if unsafe { GetDlgCtrlID(child) as u16 } == INTERACTION.get().hot {
        hover(parent, null_mut());
    }
}

pub(super) fn button_state(hwnd: HWND, pressed: bool, focused: bool) {
    let id = unsafe { GetDlgCtrlID(hwnd) } as u16;
    let mut input = INTERACTION.get();
    if pressed || input.pressed == id {
        input.pressed = if pressed { id } else { 0 };
    }
    if focused || input.focused == id {
        input.focused = if focused { id } else { 0 };
    }
    INTERACTION.set(input);
}

pub(in crate::ui) fn suspend(hwnd: HWND) {
    unsafe { KillTimer(hwnd, FRAME_TIMER) };
    frame_for(hwnd).with_borrow_mut(|slot| *slot = None);
    INTERACTION.set(Interaction::default());
}

pub(in crate::ui) fn animate(hwnd: HWND) {
    unsafe { KillTimer(hwnd, FRAME_TIMER) };
    if unsafe { IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 } {
        return suspend(hwnd);
    }
    frame_for(hwnd).with_borrow_mut(|slot| {
        if let Some(frame) = slot {
            frame.dirty = true;
            if let Some(area) = frame.scene.chart_moving {
                unsafe { InvalidateRect(hwnd, &area, 0) };
            }
            if frame.scene.title_moving {
                for shape in &frame.scene.view.shapes {
                    if let Shape::Text(area, _, Face::Title, ..) = shape {
                        unsafe { InvalidateRect(hwnd, area, 0) };
                    }
                }
            }
            for &id in &frame.scene.moving {
                let child = unsafe { GetDlgItem(hwnd, id.into()) };
                if !child.is_null() {
                    unsafe { InvalidateRect(child, null(), 0) };
                }
            }
        }
    });
}

impl Frame {
    fn new(view: &Rc<View>, width: i32, height: i32) -> Option<Self> {
        let scale = view.dpi as f32 / 96.0;
        let mut theme = Theme::light();
        let mut enabled = 1i32;
        unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                (&mut enabled as *mut i32).cast(),
                0,
            )
        };
        if enabled == 0 {
            theme.motion = 0.0;
        }
        let target = Offscreen::new(width as f32 / scale, height as f32 / scale, scale).ok()?;
        Some(Self {
            scene: Scene {
                view: view.clone(),
                interaction: INTERACTION.get(),
                moving: Vec::new(),
                title_moving: false,
                chart_moving: None,
            },
            context: cpui::Context::new(theme),
            target,
            width,
            height,
            dirty: true,
        })
    }
}

pub(super) fn blit(hwnd: HWND, dc: HDC, view: &Rc<View>, area: RECT, child: bool) {
    let mut client = RECT::default();
    unsafe { GetClientRect(hwnd, &mut client) };
    let (w, h) = (client.right, client.bottom);
    if w <= 0 || h <= 0 || unsafe { IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 } {
        return;
    }
    frame_for(hwnd).with_borrow_mut(|slot| {
        // Round the backing surface up during live resizing to reuse the font and glyph cache.
        if slot.as_ref().is_none_or(|f| {
            f.scene.view.dpi != view.dpi
                || w > f.width
                || h > f.height
                || f.width - w > 384
                || f.height - h > 384
        }) {
            *slot = Frame::new(view, (w + 63) & !63, (h + 63) & !63);
        }
        let Some(f) = slot else {
            // Offscreen creation can fail when the system has no usable UI fonts.
            if !child {
                unsafe {
                    FillRect(dc, &client, GetSysColorBrush(COLOR_WINDOW));
                    DrawTextW(
                        dc,
                        w!("界面初始化失败，请检查系统字体"),
                        -1,
                        &mut client,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                    );
                }
            }
            return;
        };
        if f.dirty || !Rc::ptr_eq(view, &f.scene.view) || f.scene.interaction != INTERACTION.get() {
            f.scene.view = view.clone();
            f.scene.interaction = INTERACTION.get();
            f.dirty = false;
            let output = f.context.frame(&mut f.target, &mut f.scene);
            if output.repaint
                && (!f.scene.moving.is_empty()
                    || f.scene.title_moving
                    || f.scene.chart_moving.is_some())
            {
                unsafe { SetTimer(hwnd, FRAME_TIMER, 15, None) };
            }
        }
        let snapshot = f.target.snapshot();
        if snapshot.pixels.is_empty() {
            return;
        }
        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biWidth = snapshot.width as i32;
        bmi.bmiHeader.biHeight = -(snapshot.height as i32);
        let (x, y) = if child { (0, 0) } else { (area.left, area.top) };
        let (width, height) = (area.right - area.left, area.bottom - area.top);
        unsafe {
            StretchDIBits(
                dc,
                x,
                y,
                width,
                height,
                area.left,
                // GDI addresses source scan lines from the bottom, even for a top-down DIB.
                snapshot.height as i32 - area.bottom,
                width,
                height,
                snapshot.pixels.as_ptr().cast(),
                &bmi,
                DIB_RGB_COLORS,
                SRCCOPY,
            );
        }
    });
}

fn logical(r: RECT, scale: f32) -> Rect {
    Rect::new(
        r.left as f32 / scale,
        r.top as f32 / scale,
        (r.right - r.left) as f32 / scale,
        (r.bottom - r.top) as f32 / scale,
    )
}

fn label(p: &mut Painter<'_>, r: Rect, text: &str, face: Face, color: Color, center: bool) {
    if text.is_empty() || r.w < 1.0 {
        return;
    }
    let font = match face {
        Face::Small => Font::ui(12.5),
        Face::Body => Font::ui(14.0),
        Face::Strong => Font::ui(14.0).weight(FontWeight(600)),
        Face::Heading => Font::ui(17.0).weight(FontWeight(600)),
        Face::Title => Font::ui(24.0).bold(),
        Face::Brand => Font::ui(17.5).weight(FontWeight(600)),
        Face::Number => Font::ui(23.0).bold(),
        Face::Code => Font::mono(15.0),
    };
    let mut display = text;
    let truncated;
    if p.measure(font, text) > r.w {
        let mut lo = 0;
        let mut hi = text.chars().count();
        let room = r.w - p.measure(font, "…");
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            let end = text.char_indices().nth(mid).map_or(text.len(), |(n, _)| n);
            if p.measure(font, &text[..end]) <= room {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        truncated = format!("{}…", text.chars().take(lo).collect::<String>());
        display = &truncated;
    }
    let x = if center {
        r.x + (r.w - p.measure(font, display)) * 0.5
    } else {
        r.x
    };
    p.text(
        font,
        (x, r.y + (r.h - font.size * 1.25) * 0.5),
        display,
        color,
    );
}

fn panel(p: &mut Painter<'_>, r: Rect, radius: f32, fill: Color, border: Color) {
    if radius == 0.0 {
        p.rect(r, fill);
        return;
    }
    if fill != border {
        p.rounded(r, radius, border);
        p.rounded(
            Rect::new(r.x + 1.0, r.y + 1.0, r.w - 2.0, r.h - 2.0),
            (radius - 1.0).max(0.0),
            fill,
        );
    } else {
        p.rounded(r, radius, fill);
    }
}

fn chart(ui: &mut Ui<'_>, r: Rect, data: &[usize], c: Palette) -> bool {
    let mut moving = false;
    let peak = (*data.iter().max().unwrap_or(&1)).max(1) as f32;
    let mut heights = [0.0; HISTORY_LEN];
    for (i, &bytes) in data.iter().rev().enumerate() {
        let target = bytes as f32 / peak;
        heights[i] = ui.animate_with(("memory", i), target, Motion::new(0.22).ease_out());
        moving |= heights[i] != target;
    }
    let style = Style::stack().absolute().left(r.x).top(r.y).w(r.w).h(r.h);
    ui.container(style).children(|ui| {
        ui.canvas(Sizing::FILL, Sizing::FILL).paint(|p| {
            let ink = Color::hex(c.ink);
            label(
                p,
                Rect::new(0.0, 0.0, 105.0, 24.0),
                "内存占用",
                Face::Small,
                Color::hex(c.soft),
                false,
            );
            let value = data.last().map_or_else(
                || "—".into(),
                |bytes| format!("{:.1} MiB", *bytes as f64 / 1_048_576.0),
            );
            label(
                p,
                Rect::new(0.0, 24.0, 106.0, 32.0),
                &value,
                Face::Brand,
                ink,
                false,
            );
            if data.is_empty() {
                return;
            }
            let right = r.w - 3.0;
            let y = |i: usize| 47.0 - 31.0 * heights[i];
            if data.len() > 1 {
                let mut path = Path::new();
                path.move_to(right, y(0));
                let dx = 99.0 / (HISTORY_LEN - 1) as f32;
                for i in 1..data.len() {
                    path.line_to(right - i as f32 * dx, y(i));
                }
                let mut fill = path.clone();
                fill.line_to(right - (data.len() - 1) as f32 * dx, 51.0)
                    .line_to(right, 51.0)
                    .close();
                let fade = [
                    ColorStop::new(ink.alpha(0.14), 0.0),
                    ColorStop::new(ink.alpha(0.0), 1.0),
                ];
                p.fill_path_gradient(
                    &fill,
                    FillRule::NonZero,
                    GradientShape::Linear(180.0),
                    &fade,
                    Rect::new(right - 99.0, 15.0, 99.0, 36.0),
                );
                p.stroke_path(&path, StrokeStyle::new(1.5).join(LineJoin::Round), ink);
            }
            p.rounded(Rect::new(right - 2.5, y(0) - 2.5, 5.0, 5.0), 2.5, ink);
        });
    });
    moving
}

impl cpui::App for Scene {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let v = &self.view;
        let scale = v.dpi as f32 / 96.0;
        let c = v.colors;
        let motion = Motion::new(0.16).ease_out();
        // Track every page even while inactive, so returning to a page starts a new transition.
        self.moving.clear();
        self.title_moving = false;
        self.chart_moving = None;
        let mut reveal = 1.0;
        for page in [
            Page::Home,
            Page::Config,
            Page::Editor,
            Page::Logs,
            Page::Settings,
        ] {
            let target = if page == v.page { 1.0 } else { 0.0 };
            let t = ui.animate_with(("page", page), target, motion);
            self.title_moving |= t != target;
            if page == v.page {
                reveal = t;
            }
        }
        ui.stack().w_fill().h_fill().children(|ui| {
            ui.canvas(Sizing::FILL, Sizing::FILL).paint(|p| {
                let (w, h) = p.size();
                p.rect(Rect::new(0.0, 0.0, w, h), Color::hex(c.bg));
                p.opaque();
                for item in &v.shapes {
                    match item {
                        Shape::Panel(area, fill, border, diameter) => panel(
                            p,
                            logical(*area, scale),
                            *diameter as f32 / (2.0 * scale),
                            Color::hex(*fill),
                            Color::hex(*border),
                        ),
                        Shape::Text(area, text, face, color, center) => {
                            let mut rect = logical(*area, scale);
                            let mut ink = Color::hex(*color);
                            if matches!(face, Face::Title) {
                                rect.y += 5.0 * (1.0 - reveal);
                                ink = ink.alpha(0.35 + 0.65 * reveal);
                            }
                            label(p, rect, text, *face, ink, *center);
                        }
                        Shape::Icon(area, icon, color) => {
                            let r = logical(*area, scale);
                            let size = if r.w > 32.0 { 24.0 } else { 17.0 };
                            p.icon(
                                *icon,
                                Rect::new(
                                    r.x + (r.w - size) * 0.5,
                                    r.y + (r.h - size) * 0.5,
                                    size,
                                    size,
                                ),
                                Color::hex(*color),
                            );
                        }
                        Shape::Chart(..) | Shape::Gutter(..) => {}
                    }
                }
            });
            for shape in &v.shapes {
                if let Shape::Chart(area, data) = shape
                    && chart(ui, logical(*area, scale), data, c)
                {
                    self.chart_moving = Some(*area);
                }
            }
            for ctrl in &v.controls {
                let Kind::Button(tone, icon) = ctrl.kind else {
                    continue;
                };
                let r = logical(ctrl.area, scale);
                let id = ctrl.id;
                let input = self.interaction;
                let style = Style::stack().absolute().left(r.x).top(r.y).w(r.w).h(r.h);
                ui.key(id, |ui| {
                    let on = matches!(tone, Tone::NavOn | Tone::Switch(true) | Tone::Segment(true));
                    let target = f32::from(on);
                    let hot = f32::from(input.hot == id);
                    let down = f32::from(input.pressed == id);
                    let amount = ui.animate_with("value", target, motion);
                    let hover = ui.animate_with("hover", hot, Motion::new(0.12));
                    let pressed = ui.animate_with("down", down, Motion::new(0.07));
                    if amount != target || hover != hot || pressed != down {
                        self.moving.push(id);
                    }
                    ui.container(style).children(|ui| {
                        ui.canvas(Sizing::FILL, Sizing::FILL).paint(|p| {
                            let state = Feedback {
                                amount,
                                hover,
                                pressed,
                                focus: input.focused == id,
                            };
                            state.draw(p, v, tone, icon, &ctrl.text);
                        });
                    });
                });
            }
        });
    }
}

struct Feedback {
    amount: f32,
    hover: f32,
    pressed: f32,
    focus: bool,
}

impl Feedback {
    fn draw(&self, p: &mut Painter<'_>, v: &View, tone: Tone, icon: Option<IconName>, text: &str) {
        use Tone::*;
        let (w, h) = p.size();
        let c = v.colors;
        let ink = Color::hex(c.ink);
        let soft = Color::hex(c.soft);
        let base = Color::hex(c.card);
        let tint = Color::hex(c.tint);
        let edge = Color::hex(c.edge);
        let hot = self.hover.max(self.pressed);
        if let Switch(_) = tone {
            let off = Color::hex(if v.dark { 0x535353 } else { 0xc8c8c8 });
            let track = off.mix(ink, self.amount).mix(soft, hot * 0.18);
            let thumb = Color::hex(0xffffff).mix(base, self.amount);
            let cy = h * 0.5;
            let cx = w * 0.5;
            if self.focus {
                panel(
                    p,
                    Rect::new(cx - 24.0, cy - 14.0, 48.0, 28.0),
                    14.0,
                    base,
                    soft,
                );
            }
            p.rounded(Rect::new(cx - 21.0, cy - 11.0, 42.0, 22.0), 11.0, track);
            let x = cx + (2.0 * self.amount - 1.0) * (10.0 - self.pressed);
            p.rounded(
                Rect::new(
                    x - 8.0 - self.pressed,
                    cy - 8.0,
                    16.0 + 2.0 * self.pressed,
                    16.0,
                ),
                8.0,
                thumb,
            );
            return;
        }
        let nav = matches!(tone, Nav | NavOn);
        let normal = soft.mix(ink, hot);
        let (fill, fg, border) = match tone {
            Nav | NavOn => {
                let fill =
                    Color::hex(c.sidebar).mix(Color::hex(c.nav), self.amount.max(hot * 0.65));
                (fill, normal.mix(ink, self.amount), fill)
            }
            Primary => {
                let fill = ink.mix(base, 0.11 * hot + 0.07 * self.pressed);
                (fill, base, fill)
            }
            Normal => (base.mix(tint, hot), ink, edge.mix(soft, hot * 0.55)),
            Danger => (
                base.mix(Color::hex(c.red), hot * 0.08),
                soft.mix(Color::hex(c.red), hot),
                base,
            ),
            Flat => (base.mix(tint, hot), normal, base),
            Segment(_) => {
                let selected = if v.dark { Color::hex(0x454545) } else { base };
                let fill = tint.mix(selected, self.amount.max(hot * 0.38));
                (
                    fill,
                    normal.mix(ink, self.amount),
                    fill.mix(edge, self.amount * 0.75),
                )
            }
            Switch(_) => return,
        };
        let pad = self.pressed;
        let radius = if matches!(tone, Segment(_)) { 6.0 } else { 8.0 };
        panel(
            p,
            Rect::new(pad, pad, w - 2.0 * pad, h - 2.0 * pad),
            radius,
            fill,
            if self.focus { soft } else { border },
        );
        let face = if matches!(tone, NavOn | Primary | Segment(true)) {
            Face::Strong
        } else {
            Face::Body
        };
        let y = self.pressed;
        if let Some(name) = icon {
            let caption = text;
            let size = if nav || caption.is_empty() {
                18.0
            } else {
                16.0
            };
            let tw = p.measure(Font::ui(14.0), caption);
            let x = if caption.is_empty() {
                (w - size) * 0.5
            } else if nav {
                13.0
            } else {
                ((w - size - 8.0 - tw) * 0.5).max(2.0)
            };
            p.icon(name, Rect::new(x, y + (h - size) * 0.5, size, size), fg);
            if !caption.is_empty() {
                let left = if nav { 43.0 } else { x + size + 8.0 };
                label(
                    p,
                    Rect::new(left, y, w - left - 2.0, h),
                    caption,
                    face,
                    fg,
                    false,
                );
            }
        } else if let Some(caption) = text.strip_suffix("  ▾") {
            label(p, Rect::new(12.0, y, w - 40.0, h), caption, face, fg, false);
            p.icon(
                IconName::ChevronDown,
                Rect::new(w - 24.0, y + (h - 14.0) * 0.5, 14.0, 14.0),
                soft,
            );
        } else {
            label(p, Rect::new(0.0, y, w, h), text, face, fg, true);
        }
    }
}

#[cfg(test)]
#[test]
fn switch_animates_then_stops_requesting_frames() {
    use std::time::{Duration, Instant};
    let view = |on| {
        let mut v = View::new(96, false);
        v.button(
            ADMIN_START,
            [0, 0, 52, 36],
            "以管理员身份启动",
            Tone::Switch(on),
        );
        v.button(LOGIN, [0, 40, 52, 36], "开机自启", Tone::Switch(false));
        Rc::new(v)
    };
    let mut frame = Frame::new(&view(false), 52, 76).unwrap();
    frame.context.set_theme(Theme::light());
    let start = Instant::now();
    let draw = |f: &mut Frame, ms| {
        f.context.input.time = Some(start + Duration::from_millis(ms));
        f.context.frame(&mut f.target, &mut f.scene).repaint
    };
    draw(&mut frame, 0);
    let off = frame.target.snapshot().pixels.clone();
    frame.scene.view = view(true);
    assert!(draw(&mut frame, 16));
    assert_eq!(frame.scene.moving, [ADMIN_START]);
    let middle = frame.target.snapshot().pixels.clone();
    for i in 2..=12 {
        draw(&mut frame, i * 16);
    }
    assert!(!draw(&mut frame, 220));
    assert!(frame.scene.moving.is_empty());
    let on = &frame.target.snapshot().pixels;
    assert!(off != middle && middle != *on && off != *on);
    assert_eq!(off[40 * 52..], on[40 * 52..]);

    frame.context.set_theme(Theme {
        motion: 0.0,
        ..Theme::light()
    });
    frame.scene.view = view(false);
    draw(&mut frame, 240);
    assert!(frame.scene.moving.is_empty());
    assert_eq!(frame.target.snapshot().pixels, off);
}
