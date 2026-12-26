use crate::{err, window::last_error};
use image::{ExtendedColorType, RgbImage, codecs::jpeg::JpegEncoder, imageops};
use skydive_core::{geometry::Rect, observation::GrayFrame, ports::DesktopError};
use windows::Win32::Graphics::Gdi::*;

pub struct Shot {
    rect: Rect,
    /// Blue, green, red, unused; top row first.
    bgrx: Vec<u8>,
}

impl Shot {
    pub fn take(rect: Rect) -> Result<Self, DesktopError> {
        if rect.is_empty() {
            return Err(DesktopError("Nothing to capture".into()));
        }
        let mut bgrx = vec![0u8; (rect.w * rect.h * 4) as usize];
        unsafe {
            let screen = GetDC(None);
            let memory = CreateCompatibleDC(Some(screen));
            let bitmap = CreateCompatibleBitmap(screen, rect.w, rect.h);
            let old = SelectObject(memory, bitmap.into());
            let copied = BitBlt(memory, 0, 0, rect.w, rect.h, Some(screen), rect.x, rect.y, SRCCOPY);
            SelectObject(memory, old);
            let mut info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: rect.w,
                    biHeight: -rect.h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let rows = GetDIBits(memory, bitmap, 0, rect.h as u32, Some(bgrx.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(memory);
            ReleaseDC(None, screen);
            copied.map_err(err("Could not capture the screen"))?;
            if rows != rect.h {
                return Err(last_error("Could not read the captured screen"));
            }
        }
        Ok(Self { rect, bgrx })
    }

    pub fn gray(&self) -> GrayFrame {
        let data = self.bgrx.chunks_exact(4).map(|p| ((p[0] as u32 * 29 + p[1] as u32 * 150 + p[2] as u32 * 77) >> 8) as u8).collect();
        GrayFrame { rect: self.rect, data }
    }

    pub fn jpeg(&self, w: u32, h: u32) -> Result<Vec<u8>, DesktopError> {
        let mut rgb = Vec::with_capacity(self.bgrx.len() / 4 * 3);
        for p in self.bgrx.chunks_exact(4) {
            rgb.extend_from_slice(&[p[2], p[1], p[0]]);
        }
        let mut img = RgbImage::from_raw(self.rect.w as u32, self.rect.h as u32, rgb).ok_or(DesktopError("Bad capture size".into()))?;
        if img.dimensions() != (w, h) {
            img = imageops::resize(&img, w, h, imageops::FilterType::Triangle);
        }
        let mut out = Vec::new();
        JpegEncoder::new_with_quality(&mut out, 82)
            .encode(&img, w, h, ExtendedColorType::Rgb8)
            .map_err(|e| DesktopError(format!("Could not encode the screenshot: {e}")))?;
        Ok(out)
    }
}
