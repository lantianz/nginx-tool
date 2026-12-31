//! Keep the native EDIT/LISTBOX scroll model, but paint and hit-test the
//! indicators in the parent. The reserved lanes never cover text or selection.
use super::*;
use paint::{Control, Kind, View};
use std::{cell::Cell, collections::HashMap};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};

#[cfg(test)]
pub(super) mod tests;

pub(super) const LANE: i32 = 14;

pub(super) fn attach(child: HWND, id: u16) {
    unsafe { SetWindowSubclass(child, Some(child_proc), id.into(), 0) };
}

// Keep WS_*SCROLL for native wheel, keyboard, caret and 32-bit range handling.
// The unbordered controls have their client origin at (0, 0).
pub(super) fn window_size(child: HWND, ctrl: &Control, dpi: i32) -> (i32, i32) {
    let r = ctrl.area;
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    if !matches!(ctrl.kind, Kind::List | Kind::Code | Kind::Read) {
        return (w, h);
    }
    unsafe {
        let mut clip = RECT::default();
        GetWindowRgnBox(child, &mut clip);
        if (clip.right, clip.bottom) != (w, h) {
            let region = CreateRectRgn(0, 0, w, h);
            // On success Windows owns the region.
            if region.is_null() || SetWindowRgn(child, region, 0) == 0 {
                DeleteObject(region);
                return (w, h);
            }
        }
        let bottom = if ctrl.id == CODE {
            GetSystemMetricsForDpi(SM_CYHSCROLL, dpi as u32)
        } else {
            0
        };
        (
            w + GetSystemMetricsForDpi(SM_CXVSCROLL, dpi as u32),
            h + bottom,
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    id: u16,
    horizontal: bool,
}

thread_local! {
    static HOT: Cell<Option<Key>> = const { Cell::new(None) };
    static DRAG: Cell<Option<(Key, i32)>> = const { Cell::new(None) };
    static RANGES: RefCell<HashMap<Key, Range>> = RefCell::new(HashMap::new());
    static ROUTING_WHEEL: Cell<bool> = const { Cell::new(false) };
}

#[derive(Clone, Copy, PartialEq)]
struct Range {
    total: i32,
    page: i32,
    pos: i32,
}

impl Key {
    fn invalidate(self, parent: HWND) {
        paint::view_for(parent, |view| {
            let Some(ctrl) = view.controls.iter().find(|c| c.id == self.id) else {
                return;
            };
            if let Some((_, r)) = lanes(ctrl, view.dpi).find(|(k, _)| *k == self) {
                unsafe { InvalidateRect(parent, &r, 0) };
            }
        });
    }

    fn range(self, child: HWND) -> Option<Range> {
        let mut info = SCROLLINFO {
            cbSize: size_of::<SCROLLINFO>() as u32,
            fMask: SIF_PAGE | SIF_POS | SIF_RANGE,
            ..Default::default()
        };
        let axis = if self.horizontal { SB_HORZ } else { SB_VERT };
        if child.is_null() || unsafe { GetScrollInfo(child, axis, &mut info) } == 0 {
            return None;
        }
        Some(Range {
            total: info.nMax - info.nMin + 1,
            page: info.nPage as i32,
            pos: info.nPos - info.nMin,
        })
    }
}

fn lanes(ctrl: &Control, dpi: i32) -> impl Iterator<Item = (Key, RECT)> {
    let id = ctrl.id;
    let r = ctrl.area;
    let width = (LANE * dpi + 48) / 96;
    [false, true].into_iter().filter_map(move |horizontal| {
        let rect = if horizontal && id == CODE {
            RECT {
                top: r.bottom,
                bottom: r.bottom + width,
                ..r
            }
        } else if !horizontal && matches!(ctrl.kind, Kind::List | Kind::Code | Kind::Read) {
            RECT {
                left: r.right,
                right: r.right + width,
                ..r
            }
        } else {
            return None;
        };
        Some((Key { id, horizontal }, rect))
    })
}

// Only invalidate changed lanes. In particular, caret movement and typing
// within the same line should not repaint the editor's surrounding frame.
fn refresh(child: HWND, id: u16) {
    let parent = unsafe { GetParent(child) };
    if parent.is_null() {
        return;
    }
    paint::view_for(parent, |view| {
        let Some(ctrl) = view.controls.iter().find(|c| c.id == id) else {
            return;
        };
        for (key, rect) in lanes(ctrl, view.dpi) {
            let Some(range) = key.range(child) else {
                continue;
            };
            let old = RANGES.with_borrow_mut(|cache| cache.insert(key, range));
            if old == Some(range) {
                continue;
            }
            unsafe { InvalidateRect(parent, &rect, 0) };
            if id == CODE && !key.horizontal {
                let r = ctrl.area;
                let numbers = RECT {
                    left: r.left - 50 * view.dpi / 96,
                    right: r.left,
                    ..r
                };
                unsafe { InvalidateRect(parent, &numbers, 0) };
            }
        }
    });
}

unsafe extern "system" fn child_proc(
    child: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        if msg == WM_NCDESTROY {
            RemoveWindowSubclass(child, Some(child_proc), id);
        }
        let result = if id == usize::from(CODE) && msg == WM_MOUSEWHEEL && wp & 4 != 0 {
            // MK_SHIFT. Preserve partial wheel deltas for precision touchpads.
            let delta = (wp >> 16) as i16;
            DefSubclassProc(
                child,
                WM_MOUSEHWHEEL,
                (delta.wrapping_neg() as u16 as usize) << 16,
                lp,
            )
        } else {
            DefSubclassProc(child, msg, wp, lp)
        };
        // Native scrolling can move existing pixels without sending WM_PAINT.
        if matches!(
            msg,
            WM_PAINT
                | WM_VSCROLL
                | WM_HSCROLL
                | WM_MOUSEWHEEL
                | WM_MOUSEHWHEEL
                | WM_KEYDOWN
                | WM_SETTEXT
                | WM_CHAR
                | WM_TIMER
                | EM_LINESCROLL
                | EM_SCROLLCARET
                | LB_SETTOPINDEX
                | LB_SETCURSEL
                | LB_SETCOUNT
        ) {
            refresh(child, id as u16);
        }
        result
    }
}

struct Bar {
    key: Key,
    child: HWND,
    rect: RECT,
    page: i32,
    max: i32,
    pos: i32,
    travel: i32,
    start: i32,
    length: i32,
}

fn scale(value: i32, numerator: i32, denominator: i32) -> i32 {
    ((i64::from(value) * i64::from(numerator) + i64::from(denominator / 2))
        / i64::from(denominator)) as i32
}

impl Bar {
    fn read(parent: HWND, key: Key, rect: RECT, dpi: i32) -> Option<Self> {
        let child = unsafe { GetDlgItem(parent, key.id.into()) };
        let size = if key.horizontal {
            rect.right - rect.left
        } else {
            rect.bottom - rect.top
        };
        let Range { total, page, pos } = key.range(child)?;
        if size < 2 || page <= 0 || total <= page {
            return None;
        }
        let max = total - page;
        let pos = pos.clamp(0, max);
        let length = scale(page, size, total).max(28 * dpi / 96).min(size - 1);
        let travel = size - length;
        let start = if travel > 1 && pos > 0 && pos < max {
            scale(pos, travel, max).clamp(1, travel - 1)
        } else {
            scale(pos, travel, max)
        };
        Some(Self {
            key,
            child,
            rect,
            page,
            max,
            pos,
            travel,
            start,
            length,
        })
    }

    fn draw(&self, dc: HDC, view: &View) {
        let dragging = DRAG.get().is_some_and(|(key, _)| key == self.key);
        let hot = dragging || HOT.get() == Some(self.key);
        let color = if dragging {
            view.colors.soft
        } else if hot {
            view.colors.muted
        } else if view.dark {
            0x606060
        } else {
            0xbababa
        };
        let width = (if hot { 8 } else { 4 } * view.dpi + 48) / 96;
        let mut r = self.rect;
        if self.key.horizontal {
            r.left += self.start;
            r.right = r.left + self.length;
            r.top = (r.top + r.bottom - width) / 2;
            r.bottom = r.top + width;
        } else {
            r.top += self.start;
            r.bottom = r.top + self.length;
            r.left = (r.left + r.right - width) / 2;
            r.right = r.left + width;
        }
        surface::rounded(dc, r, color, color, width);
    }

    fn offset(&self, point: POINT) -> i32 {
        if self.key.horizontal {
            point.x - self.rect.left
        } else {
            point.y - self.rect.top
        }
    }

    fn seek(&self, position: i32) {
        let to = position.clamp(0, self.max);
        if self.pos == to {
            return;
        }
        unsafe {
            if self.key.horizontal {
                SendMessageW(
                    self.child,
                    WM_HSCROLL,
                    (to as usize) << 16 | SB_THUMBPOSITION as usize,
                    0,
                );
            } else if matches!(self.key.id, CODE | LOG_DETAIL | PORT_DETAIL) {
                SendMessageW(self.child, EM_LINESCROLL, 0, (to - self.pos) as isize);
            } else {
                SendMessageW(self.child, LB_SETTOPINDEX, to as usize, 0);
            }
        }
    }

    fn drag(&self, point: POINT, grab: i32) {
        let offset = (self.offset(point) - grab).clamp(0, self.travel);
        if offset != self.start {
            self.seek(scale(offset, self.max, self.travel));
        }
    }
}

pub(super) fn draw(parent: HWND, dc: HDC, view: &View) {
    for ctrl in &view.controls {
        for (key, rect) in lanes(ctrl, view.dpi) {
            if let Some(bar) = Bar::read(parent, key, rect, view.dpi) {
                bar.draw(dc, view);
            }
        }
    }
}

fn hover(parent: HWND, key: Option<Key>) {
    let old = HOT.replace(key);
    if old != key {
        for k in [old, key].into_iter().flatten() {
            k.invalidate(parent);
        }
        if key.is_some() {
            unsafe {
                TrackMouseEvent(&mut TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: parent,
                    ..Default::default()
                });
            }
        }
    }
}

pub(super) fn input(parent: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> bool {
    if msg == WM_MOUSELEAVE && DRAG.get().is_some() {
        return true;
    }
    if matches!(msg, WM_CAPTURECHANGED | WM_CANCELMODE | WM_MOUSELEAVE) {
        DRAG.set(None);
        hover(parent, None);
        return false;
    }
    let mut point = POINT {
        x: lp as i16 as i32,
        y: (lp >> 16) as i16 as i32,
    };
    let wheel = matches!(msg, WM_MOUSEWHEEL | WM_MOUSEHWHEEL);
    if wheel {
        // DefWindowProc can send an unhandled wheel message back to the parent.
        if ROUTING_WHEEL.get() {
            return false;
        }
        unsafe { ScreenToClient(parent, &mut point) };
    }
    let drag = DRAG.get();
    let bar = paint::view_for(parent, |view| {
        view.controls
            .iter()
            .flat_map(|c| lanes(c, view.dpi))
            .find_map(|(key, rect)| {
                let hit = match drag {
                    Some((target, _)) => target == key,
                    None => unsafe { PtInRect(&rect, point) != 0 },
                };
                if hit {
                    Bar::read(parent, key, rect, view.dpi)
                } else {
                    None
                }
            })
    });
    if msg == WM_LBUTTONUP
        && let Some((_, grab)) = drag
    {
        if let Some(b) = &bar {
            b.drag(point, grab);
        }
        DRAG.set(None);
        unsafe { ReleaseCapture() };
        hover(
            parent,
            bar.as_ref()
                .filter(|b| unsafe { PtInRect(&b.rect, point) != 0 })
                .map(|b| b.key),
        );
        return true;
    }
    if wheel {
        let id = bar.map(|b| b.key.id).or_else(|| {
            paint::view_for(parent, |view| {
                let r = view.controls.iter().find(|c| c.id == CODE)?.area;
                let gutter = RECT {
                    left: r.left - 50 * view.dpi / 96,
                    right: r.left,
                    ..r
                };
                (unsafe { PtInRect(&gutter, point) } != 0).then_some(CODE)
            })
        });
        if let Some(id) = id
            && (msg == WM_MOUSEWHEEL || id == CODE)
        {
            ROUTING_WHEEL.set(true);
            unsafe { SendMessageW(GetDlgItem(parent, id.into()), msg, wp, lp) };
            ROUTING_WHEEL.set(false);
            return true;
        }
        return false;
    }
    hover(parent, bar.as_ref().map(|b| b.key));
    let Some(b) = bar else { return false };
    let at = b.offset(point);
    if let Some((_, grab)) = drag {
        b.drag(point, grab);
    } else if msg == WM_LBUTTONDOWN {
        if at < b.start {
            b.seek(b.pos - b.page);
        } else if at >= b.start + b.length {
            b.seek(b.pos + b.page);
        } else {
            unsafe { SetCapture(parent) };
            DRAG.set(Some((b.key, at - b.start)));
            b.key.invalidate(parent);
        }
    }
    true
}
