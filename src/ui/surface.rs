//! Antialiased native surfaces, no GPU loop or third-party renderer.
use super::*;
use windows_sys::Win32::Graphics::GdiPlus as gp;

pub(super) struct Session(usize);
impl Session {
    pub fn start() -> Result<Self> {
        let mut token = 0;
        let init = gp::GdiplusStartupInput {
            GdiplusVersion: 1,
            DebugEventCallback: 0,
            SuppressBackgroundThread: 0,
            SuppressExternalCodecs: 1,
        };
        ensure!(
            unsafe { gp::GdiplusStartup(&mut token, &init, null_mut()) } == gp::Ok,
            "系统图形组件初始化失败"
        );
        Ok(Self(token))
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        unsafe {
            gp::GdiplusShutdown(self.0);
        }
    }
}

pub(super) fn rounded(dc: HDC, r: RECT, fill: u32, edge: u32, diameter: i32) {
    let mut graphics = null_mut();
    let mut path = null_mut();
    let mut brush = null_mut();
    let mut pen = null_mut();
    unsafe {
        if gp::GdipCreateFromHDC(dc, &mut graphics) != gp::Ok {
            return;
        }
        gp::GdipSetSmoothingMode(graphics, gp::SmoothingModeAntiAlias);
        gp::GdipCreatePath(gp::FillModeAlternate, &mut path);
        let d = diameter.min(r.right - r.left - 1).min(r.bottom - r.top - 1) as f32;
        let x = r.left as f32;
        let y = r.top as f32;
        let right = (r.right - 1) as f32 - d;
        let bottom = (r.bottom - 1) as f32 - d;
        for (left, top, angle) in [
            (x, y, 180.),
            (right, y, 270.),
            (right, bottom, 0.),
            (x, bottom, 90.),
        ] {
            gp::GdipAddPathArc(path, left, top, d, d, angle, 90.);
        }
        gp::GdipClosePathFigure(path);
        gp::GdipCreateSolidFill(0xff000000 | fill, &mut brush);
        gp::GdipFillPath(graphics, brush.cast(), path);
        gp::GdipCreatePen1(0xff000000 | edge, 1., gp::UnitPixel, &mut pen);
        gp::GdipDrawPath(graphics, pen, path);
        gp::GdipDeletePen(pen);
        gp::GdipDeleteBrush(brush.cast());
        gp::GdipDeletePath(path);
        gp::GdipDeleteGraphics(graphics);
    }
}
