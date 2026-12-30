use super::*;
use std::cell::Cell;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Tone {
    Normal,
    Primary,
    Danger,
    Nav,
    NavOn,
    Flat,
    Segment(bool),
    Switch(bool),
}

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Button(Tone),
    Field,
    Code,
    Read,
    List,
}

#[derive(Clone)]
pub(super) struct Control {
    pub id: u16,
    pub area: RECT,
    pub kind: Kind,
    pub text: String,
}

#[derive(Clone, Copy)]
pub(super) struct Palette {
    pub bg: u32,
    pub card: u32,
    pub ink: u32,
    pub soft: u32,
    pub edge: u32,
    pub accent: u32,
    pub tint: u32,
    pub red: u32,
    pub sidebar: u32,
    pub nav: u32,
    pub faint: u32,
    pub green: u32,
    pub muted: u32,
}
impl Palette {
    fn new(dark: bool) -> Self {
        if dark {
            Self {
                bg: 0x151515,
                card: 0x151515,
                ink: 0xf6f6f6,
                soft: 0xa6a6a6,
                edge: 0x363636,
                accent: 0xf4f4f4,
                tint: 0x282828,
                red: 0xff8585,
                sidebar: 0x1b1b1b,
                nav: 0x323232,
                faint: 0x222222,
                green: 0x44bd82,
                muted: 0x787878,
            }
        } else {
            Self {
                bg: 0xffffff,
                card: 0xffffff,
                ink: 0x181818,
                soft: 0x656565,
                edge: 0xe3e3e3,
                accent: 0x191919,
                tint: 0xf3f3f3,
                red: 0xba3434,
                sidebar: 0xf8f8f8,
                nav: 0xeaeaea,
                faint: 0xf7f7f7,
                green: 0x1c9b60,
                muted: 0x919191,
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Face {
    Small,
    Body,
    Strong,
    Title,
    Code,
    Brand,
    Symbol,
    Heading,
    Icon,
    SmallIcon,
    Number,
}
pub(super) type Box4 = [i32; 4];
enum Shape {
    Gutter(HWND, RECT),
    Panel(RECT, u32, u32, i32),
    Text(RECT, String, Face, u32, bool),
}
pub(super) struct View {
    pub controls: Vec<Control>,
    shapes: Vec<Shape>,
    pub colors: Palette,
    pub dpi: i32,
    pub dark: bool,
}

impl View {
    pub fn new(dpi: i32, dark: bool) -> Self {
        Self {
            controls: Vec::new(),
            shapes: Vec::new(),
            colors: Palette::new(dark),
            dpi,
            dark,
        }
    }
    fn rect(&self, [x, y, w, h]: Box4) -> RECT {
        let scale = |d: i32| (d * self.dpi + 48) / 96;
        RECT {
            left: scale(x),
            top: scale(y),
            right: scale(x + w),
            bottom: scale(y + h),
        }
    }
    pub fn panel(&mut self, b: Box4, fill: u32, border: u32, r: i32) {
        self.shapes
            .push(Shape::Panel(self.rect(b), fill, border, r * self.dpi / 96));
    }
    pub fn card(&mut self, b: Box4) {
        self.panel(b, self.colors.card, self.colors.edge, 24);
    }
    pub fn label(&mut self, b: Box4, text: impl Into<String>, face: Face, color: u32) {
        self.shapes
            .push(Shape::Text(self.rect(b), text.into(), face, color, false));
    }
    pub fn center(&mut self, b: Box4, text: impl Into<String>, face: Face, color: u32) {
        self.shapes
            .push(Shape::Text(self.rect(b), text.into(), face, color, true));
    }
    pub fn button(&mut self, id: u16, b: Box4, text: impl Into<String>, tone: Tone) {
        self.controls.push(Control {
            id,
            area: self.rect(b),
            kind: Kind::Button(tone),
            text: text.into(),
        });
    }
    pub fn line_numbers(&mut self, hwnd: HWND) {
        if let Some(ctrl) = self.controls.iter().find(|c| c.id == CODE) {
            let r = ctrl.area;
            let rect = RECT {
                left: r.left - 50 * self.dpi / 96,
                right: r.left - 9 * self.dpi / 96,
                ..r
            };
            self.shapes.push(Shape::Gutter(hwnd, rect));
        }
    }
    pub fn input(&mut self, id: u16, [x, y, w, h]: Box4, kind: Kind) {
        let b = match kind {
            Kind::List => [x, y, w - scroll::LANE, h],
            Kind::Field => {
                self.panel([x, y, w, h], self.colors.card, self.colors.edge, 15);
                [x + 10, y + (h - 22) / 2 + 1, w - 20, 22]
            }
            _ => {
                self.panel([x, y, w, h], self.colors.card, self.colors.edge, 18);
                let left = if id == CODE { 64 } else { 12 };
                let bottom = if id == CODE { 3 + scroll::LANE } else { 10 };
                [
                    x + left,
                    y + 10,
                    w - left - 3 - scroll::LANE,
                    h - 10 - bottom,
                ]
            }
        };
        self.controls.push(Control {
            id,
            area: self.rect(b),
            kind,
            text: String::new(),
        });
    }
}

fn rgb(color: u32) -> u32 {
    color.swap_bytes() >> 8
}

struct Fonts([HFONT; 11]);
impl Fonts {
    fn new(dpi: i32) -> Self {
        let make = |size: i32, weight: u32, name: &str| unsafe {
            CreateFontW(
                -(size * dpi + 48) / 96,
                0,
                0,
                0,
                weight as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                0,
                0,
                CLEARTYPE_QUALITY as u32,
                0,
                wide(name).as_ptr(),
            )
        };
        let base = "Microsoft YaHei UI";
        Self([
            make(12, 400, base),
            make(14, 400, base),
            make(14, 600, base),
            make(25, 700, base),
            make(16, 400, "Consolas"),
            make(18, 700, "Segoe UI"),
            make(17, 400, "Segoe MDL2 Assets"),
            make(17, 600, base),
            make(15, 400, "Segoe MDL2 Assets"),
            make(11, 400, "Segoe MDL2 Assets"),
            make(24, 600, "Segoe UI"),
        ])
    }
}
impl Drop for Fonts {
    fn drop(&mut self) {
        for &f in &self.0 {
            unsafe {
                DeleteObject(f);
            }
        }
    }
}

struct Paint {
    view: View,
    fonts: Fonts,
}
type RowText = Box<dyn Fn(usize) -> Option<String>>;
thread_local! {
    static ROWS:RefCell<std::collections::HashMap<u16,RowText>>=RefCell::new(std::collections::HashMap::new());
    static PAINT:RefCell<Paint>=RefCell::new(Paint{view:View::new(96,false),fonts:Fonts::new(96)});
    static HOVER:Cell<HWND>=const{Cell::new(null_mut())};
}

pub(super) fn set_rows(id: u16, rows: RowText) {
    ROWS.with_borrow_mut(|map| {
        map.insert(id, rows);
    });
}

pub(super) fn clear_rows(id: u16) {
    ROWS.with_borrow_mut(|map| {
        map.remove(&id);
    });
}

pub(super) fn hover(hwnd: HWND) {
    HOVER.with(|v| {
        let old = v.replace(hwnd);
        if old != hwnd {
            unsafe {
                if !old.is_null() {
                    InvalidateRect(old, null(), 0);
                }
                if !hwnd.is_null() {
                    InvalidateRect(hwnd, null(), 0);
                }
            }
        }
    });
}

impl Paint {
    fn panel(&self, dc: HDC, r: RECT, fill: u32, edge: u32, radius: i32) {
        if radius > 0 {
            surface::rounded(dc, r, fill, edge, radius);
            return;
        }
        unsafe {
            let brush = SelectObject(dc, GetStockObject(DC_BRUSH));
            let pen = SelectObject(dc, GetStockObject(DC_PEN));
            SetDCBrushColor(dc, rgb(fill));
            SetDCPenColor(dc, rgb(edge));
            RoundRect(dc, r.left, r.top, r.right, r.bottom, radius, radius);
            SelectObject(dc, pen);
            SelectObject(dc, brush);
        }
    }
    fn text(&self, dc: HDC, mut r: RECT, value: &str, face: Face, color: u32, center: bool) {
        let flags = DT_SINGLELINE
            | DT_VCENTER
            | DT_NOPREFIX
            | DT_END_ELLIPSIS
            | if center { DT_CENTER } else { DT_LEFT };
        unsafe {
            let font = SelectObject(dc, self.fonts.0[face as usize]);
            SetBkMode(dc, TRANSPARENT as i32);
            SetTextColor(dc, rgb(color));
            DrawTextW(dc, wide(value).as_ptr(), -1, &mut r, flags);
            SelectObject(dc, font);
        }
    }
    fn background(&self, dc: HDC, rect: RECT) {
        self.panel(dc, rect, self.view.colors.bg, self.view.colors.bg, 0);
        for shape in &self.view.shapes {
            let bounds = match shape {
                Shape::Gutter(_, r) | Shape::Panel(r, ..) | Shape::Text(r, ..) => r,
            };
            if bounds.right <= rect.left
                || bounds.left >= rect.right
                || bounds.bottom <= rect.top
                || bounds.top >= rect.bottom
            {
                continue;
            }
            match shape {
                Shape::Gutter(hwnd, r) => self.gutter(dc, *hwnd, *r),
                Shape::Panel(r, fill, border, radius) => {
                    self.panel(dc, *r, *fill, *border, *radius)
                }
                Shape::Text(r, text, face, color, center) => {
                    self.text(dc, *r, text, *face, *color, *center)
                }
            }
        }
    }

    fn gutter(&self, dc: HDC, hwnd: HWND, r: RECT) {
        unsafe {
            let code = GetDlgItem(hwnd, CODE.into());
            if code.is_null() {
                return;
            }
            let first = SendMessageW(code, EM_GETFIRSTVISIBLELINE, 0, 0);
            let count = SendMessageW(code, EM_GETLINECOUNT, 0, 0);
            let original = SelectObject(dc, self.fonts.0[Face::Code as usize]);
            let mut metrics = TEXTMETRICW::default();
            GetTextMetricsW(dc, &mut metrics);
            SelectObject(dc, original);
            let line_height = metrics.tmHeight.max(1);
            let mut top = r.top;
            for index in first..count {
                if top + line_height > r.bottom {
                    break;
                }
                self.text(
                    dc,
                    RECT {
                        top,
                        bottom: top + line_height,
                        ..r
                    },
                    &(index + 1).to_string(),
                    Face::Small,
                    self.view.colors.muted,
                    true,
                );
                top += line_height;
            }
        }
    }
    fn item(&self, d: &DRAWITEMSTRUCT) {
        let c = self.view.colors;
        let dc = d.hDC;
        let mut r = d.rcItem;
        let active = d.itemState & ODS_SELECTED != 0;
        let focus = d.itemState & ODS_FOCUS != 0;
        let unit = |v: i32| v * self.view.dpi / 96;
        if d.CtlType == ODT_LISTBOX {
            let bg = if active { c.tint } else { c.card };
            self.panel(dc, r, c.card, c.card, 0);
            r.top += unit(2);
            r.bottom -= unit(2);
            if active {
                self.panel(dc, r, bg, if focus { c.edge } else { bg }, unit(14));
            }
            if d.itemID == u32::MAX {
                return;
            }
            let Some(text) = ROWS.with_borrow(|map| map.get(&(d.CtlID as u16))?(d.itemID as usize))
            else {
                return;
            };
            if d.CtlID == u32::from(SERVERS) && text.contains('\t') {
                let cols: Vec<_> = text.split('\t').collect();
                let width = r.right - r.left;
                if cols.len() == 6 {
                    let start = |pct: i32| r.left + width * pct / 100 + unit(13);
                    let summary = RECT {
                        left: start(0),
                        right: start(37) - unit(18),
                        ..r
                    };
                    if cols[1].is_empty() {
                        self.text(dc, summary, cols[0], Face::Strong, c.ink, false);
                    } else {
                        let mid = r.top + unit(30);
                        self.text(
                            dc,
                            RECT {
                                top: r.top + unit(5),
                                bottom: mid,
                                ..summary
                            },
                            cols[0],
                            Face::Strong,
                            c.ink,
                            false,
                        );
                        self.text(
                            dc,
                            RECT {
                                top: mid,
                                bottom: r.bottom - unit(5),
                                ..summary
                            },
                            cols[1],
                            Face::Small,
                            c.soft,
                            false,
                        );
                    }
                    for (at, end, idx) in [(37, 59, 2), (59, 72, 3), (72, 86, 4)] {
                        self.text(
                            dc,
                            RECT {
                                left: start(at),
                                right: start(end) - unit(16),
                                ..r
                            },
                            cols[idx],
                            Face::Body,
                            c.ink,
                            false,
                        );
                    }
                    let on = cols[5] == "启用";
                    let dot = if on { c.green } else { c.muted };
                    let y = (r.top + r.bottom) / 2 - unit(3);
                    self.panel(
                        dc,
                        RECT {
                            left: start(86),
                            top: y,
                            right: start(86) + unit(7),
                            bottom: y + unit(7),
                        },
                        dot,
                        dot,
                        unit(7),
                    );
                    self.text(
                        dc,
                        RECT {
                            left: start(86) + unit(14),
                            ..r
                        },
                        cols[5],
                        Face::Body,
                        c.ink,
                        false,
                    );
                    return;
                }
            }
            let (top, bottom) = text.split_once('\n').unwrap_or((&text, ""));
            r.left += unit(14);
            r.right -= unit(12);
            let mid = r.top + unit(30);
            self.text(
                dc,
                RECT {
                    top: r.top + unit(4),
                    bottom: mid,
                    ..r
                },
                top,
                Face::Strong,
                if active { c.accent } else { c.ink },
                false,
            );
            self.text(
                dc,
                RECT {
                    top: mid,
                    bottom: r.bottom - unit(5),
                    ..r
                },
                bottom,
                Face::Small,
                c.soft,
                false,
            );
            return;
        }
        let Some(ctrl) = self
            .view
            .controls
            .iter()
            .find(|v| u32::from(v.id) == d.CtlID)
        else {
            return;
        };
        let Kind::Button(tone) = ctrl.kind else {
            return;
        };
        let hovered = HOVER.with(|v| v.get() == d.hwndItem);
        let nav = matches!(tone, Tone::Nav | Tone::NavOn);
        let back = if nav {
            c.sidebar
        } else if matches!(tone, Tone::Segment(_)) {
            c.tint
        } else {
            c.card
        };
        self.panel(dc, r, back, back, 0);
        if let Tone::Switch(on) = tone {
            let cx = (r.left + r.right) / 2;
            let cy = (r.top + r.bottom) / 2;
            let track = if on {
                c.ink
            } else if self.view.dark {
                0x555555
            } else {
                0xcccccc
            };
            let gap = if active { unit(7) } else { unit(9) };
            let x = cx + if on { gap } else { -gap };
            let thumb = if on { c.card } else { 0xffffff };
            self.panel(
                dc,
                RECT {
                    left: cx - unit(20),
                    top: cy - unit(11),
                    right: cx + unit(20),
                    bottom: cy + unit(11),
                },
                track,
                if focus || hovered { c.soft } else { track },
                unit(22),
            );
            self.panel(
                dc,
                RECT {
                    left: x - unit(8),
                    top: cy - unit(8),
                    right: x + unit(8),
                    bottom: cy + unit(8),
                },
                thumb,
                thumb,
                unit(16),
            );
            return;
        }
        let primary = if active || hovered {
            if self.view.dark { 0xd6d6d6 } else { 0x373737 }
        } else {
            c.ink
        };
        let (fill, fg, border) = match tone {
            Tone::NavOn => (c.nav, c.ink, c.nav),
            Tone::Nav => {
                let f = if hovered { c.nav } else { c.sidebar };
                (f, if hovered { c.ink } else { c.soft }, f)
            }
            Tone::Primary => (primary, c.card, primary),
            Tone::Danger => (
                if hovered { c.tint } else { c.card },
                if hovered { c.red } else { c.soft },
                c.card,
            ),
            Tone::Flat => (
                if hovered { c.tint } else { c.card },
                if hovered { c.ink } else { c.soft },
                c.card,
            ),
            Tone::Normal => (
                if hovered || active { c.faint } else { c.card },
                c.ink,
                if hovered { c.muted } else { c.edge },
            ),
            Tone::Segment(true) => (
                if self.view.dark { 0x404040 } else { c.card },
                c.ink,
                c.edge,
            ),
            Tone::Segment(false) => (c.tint, if hovered { c.ink } else { c.soft }, c.tint),
            Tone::Switch(_) => return,
        };
        let frame = if (focus || active) && tone != Tone::Primary {
            c.muted
        } else {
            border
        };
        self.panel(
            dc,
            r,
            fill,
            frame,
            unit(if nav {
                16
            } else if matches!(tone, Tone::Segment(_)) {
                12
            } else {
                15
            }),
        );
        if active {
            r.top += unit(2);
        }
        let face = if matches!(tone, Tone::NavOn | Tone::Primary | Tone::Segment(true)) {
            Face::Strong
        } else {
            Face::Body
        };
        if let Some((symbol, label)) = ctrl.text.split_once('|') {
            if label.is_empty() {
                self.text(dc, r, symbol, Face::Symbol, fg, true);
            } else if nav {
                self.text(
                    dc,
                    RECT {
                        right: r.left + unit(45),
                        ..r
                    },
                    symbol,
                    Face::Symbol,
                    fg,
                    true,
                );
                r.left += unit(44);
                self.text(dc, r, label, face, fg, false);
            } else {
                let mut extent = SIZE::default();
                let buf = wide(label);
                unsafe {
                    let old = SelectObject(dc, self.fonts.0[face as usize]);
                    GetTextExtentPoint32W(dc, buf.as_ptr(), buf.len() as i32 - 1, &mut extent);
                    SelectObject(dc, old);
                }
                let x = (r.left + r.right - extent.cx - unit(23)) / 2;
                self.text(
                    dc,
                    RECT {
                        left: x,
                        right: x + unit(16),
                        ..r
                    },
                    symbol,
                    Face::Icon,
                    fg,
                    true,
                );
                r.left = x + unit(23);
                self.text(dc, r, label, face, fg, false);
            }
        } else if let Some(label) = ctrl.text.strip_suffix("  ▾") {
            self.text(
                dc,
                RECT {
                    left: r.left + unit(12),
                    right: r.right - unit(26),
                    ..r
                },
                label,
                Face::Body,
                fg,
                false,
            );
            self.text(
                dc,
                RECT {
                    left: r.right - unit(29),
                    ..r
                },
                "\u{e70d}",
                Face::SmallIcon,
                c.soft,
                true,
            );
        } else {
            self.text(dc, r, &ctrl.text, face, fg, true);
        }
    }
}

pub(super) fn install(view: View) {
    PAINT.with_borrow_mut(|p| {
        if p.view.dpi != view.dpi {
            p.fonts = Fonts::new(view.dpi);
        }
        p.view = view;
    });
}

pub(super) fn with_view<T>(f: impl FnOnce(&View) -> T) -> T {
    PAINT.with_borrow(|p| f(&p.view))
}

pub(super) fn font(code: bool) -> HFONT {
    PAINT.with_borrow(|p| p.fonts.0[if code { Face::Code } else { Face::Body } as usize])
}

pub(super) fn color(dc: HDC) -> LRESULT {
    PAINT.with_borrow(|p| unsafe {
        SetTextColor(dc, rgb(p.view.colors.ink));
        SetBkColor(dc, rgb(p.view.colors.card));
        SetDCBrushColor(dc, rgb(p.view.colors.card));
        GetStockObject(DC_BRUSH) as isize
    })
}

pub(super) fn draw(d: &DRAWITEMSTRUCT) {
    PAINT.with_borrow(|p| p.item(d));
}

pub(super) fn paint(hwnd: HWND) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(hwnd, &mut ps);
        let r = ps.rcPaint;
        let (width, height) = (r.right - r.left, r.bottom - r.top);
        if width > 0 && height > 0 {
            let memory = CreateCompatibleDC(dc);
            let bitmap = CreateCompatibleBitmap(dc, width, height);
            let render = |target| {
                PAINT.with_borrow(|p| {
                    p.background(target, r);
                    scroll::draw(hwnd, target, &p.view);
                });
            };
            if !memory.is_null() && !bitmap.is_null() {
                let old = SelectObject(memory, bitmap);
                SetViewportOrgEx(memory, -r.left, -r.top, null_mut());
                render(memory);
                BitBlt(
                    dc, r.left, r.top, width, height, memory, r.left, r.top, SRCCOPY,
                );
                SelectObject(memory, old);
            } else {
                render(dc);
            }
            DeleteObject(bitmap);
            DeleteDC(memory);
        }
        EndPaint(hwnd, &ps);
    }
}

#[cfg(test)]
pub(super) fn snapshot(app: &App, name: &str) {
    let Ok(dir) = std::env::var("NGINX_TOOL_SNAPSHOTS") else {
        return;
    };
    unsafe {
        let mut r = RECT::default();
        GetClientRect(app.hwnd, &mut r);
        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = r.right;
        bmi.bmiHeader.biHeight = -r.bottom;
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        let dc = CreateCompatibleDC(null_mut());
        let mut bits = null_mut();
        let bm = CreateDIBSection(dc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        assert!(!bits.is_null());
        let old = SelectObject(dc, bm);
        PAINT.with_borrow(|p| {
            p.background(dc, r);
            scroll::draw(app.hwnd, dc, &p.view);
        });
        for id in &app.visible {
            let hwnd = app.control(*id);
            let mut area = RECT::default();
            GetWindowRect(hwnd, &mut area);
            let mut pt = POINT {
                x: area.left,
                y: area.top,
            };
            ScreenToClient(app.hwnd, &mut pt);
            let mark = SaveDC(dc);
            SetViewportOrgEx(dc, pt.x, pt.y, null_mut());
            // WM_PRINT doesn't apply the window region used by the compositor.
            let mut clip = RECT::default();
            let region = GetWindowRgnBox(hwnd, &mut clip);
            if region == 0 {
                clip.right = area.right - area.left;
                clip.bottom = area.bottom - area.top;
            }
            IntersectClipRect(dc, clip.left, clip.top, clip.right, clip.bottom);
            SendMessageW(
                hwnd,
                WM_PRINT,
                dc as usize,
                (PRF_ERASEBKGND | PRF_CLIENT | if region == 0 { PRF_NONCLIENT } else { 0 })
                    as isize,
            );
            RestoreDC(dc, mark);
        }
        GdiFlush();
        let buf = std::slice::from_raw_parts(bits.cast::<u8>(), (r.right * r.bottom * 4) as usize);
        std::fs::write(format!("{dir}/{name}-{}-{}.bgra", r.right, r.bottom), buf).unwrap();
        SelectObject(dc, old);
        DeleteObject(bm);
        DeleteDC(dc);
    }
}
