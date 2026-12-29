use std::collections::HashMap;

use objc2::{AnyThread, MainThreadMarker};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSImage, NSImageScaling, NSImageView, NSWindow, NSWindowOrderingMode,
};
use objc2_core_foundation::{CFRetained, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    kCGColorSpaceSRGB, CGBitmapContextCreate, CGColorSpace, CGContext, CGDisplayBounds, CGImage,
    CGImageAlphaInfo, CGImageByteOrderInfo, CGMainDisplayID, CGWindowListCreate,
    CGWindowListOption,
};
use tauri::WebviewWindow;

use super::{bmp_skeleton, CropRect};

pub(super) type FrameImage = CFRetained<CGImage>;
const BACKDROP_TAG: isize = 0x58475353;

/// ScreenCaptureKit does not promise front-to-back order. WindowServer returns
/// raw CGWindowID values (not CFNumbers) in this array.
pub(super) fn window_order() -> Option<HashMap<u32, u32>> {
    let ids = CGWindowListCreate(
        CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements,
        0,
    )?;
    Some(
        (0..ids.count())
            .map(|i| {
                let id = unsafe { ids.value_at_index(i) } as usize as u32;
                (id, i as u32)
            })
            .collect(),
    )
}

fn appkit_frame(origin: (i32, i32), size: (u32, u32), primary_height: f64) -> CGRect {
    CGRect::new(
        CGPoint::new(
            origin.0 as f64,
            primary_height - origin.1 as f64 - size.1 as f64,
        ),
        CGSize::new(size.0 as f64, size.1 as f64),
    )
}

/// AppKit uses bottom-left points. Move and resize atomically, without using
/// the backing scale of the screen the hidden window was previously on.
pub(super) fn stage(window: &WebviewWindow, origin: (i32, i32), size: (u32, u32)) {
    let Ok(ptr) = window.ns_window() else { return };
    let ns_window = unsafe { &*ptr.cast::<NSWindow>() };
    let frame = appkit_frame(origin, size, CGDisplayBounds(CGMainDisplayID()).size.height);
    if ns_window.frame() != frame {
        ns_window.setFrame_display(frame, false);
    }
}

pub(super) fn clear_frame(window: &WebviewWindow) {
    let Ok(ptr) = window.ns_window() else { return };
    let ns_window = unsafe { &*ptr.cast::<NSWindow>() };
    if let Some(backdrop) = ns_window
        .contentView()
        .and_then(|view| view.viewWithTag(BACKDROP_TAG))
    {
        backdrop.removeFromSuperview();
    }
}

pub(super) fn show_frame(window: &WebviewWindow, image: &CGImage) -> Result<(), String> {
    let mtm = MainThreadMarker::new().ok_or("截图窗口需要在主线程显示")?;
    let ptr = window.ns_window().map_err(|error| error.to_string())?;
    let ns_window = unsafe { &*ptr.cast::<NSWindow>() };
    let parent = ns_window.contentView().ok_or("无法获取截图窗口视图")?;
    let bounds = parent.bounds();
    let image = NSImage::initWithCGImage_size(NSImage::alloc(), image, bounds.size);
    let backdrop = NSImageView::imageViewWithImage(&image, mtm);
    backdrop.setTag(BACKDROP_TAG);
    backdrop.setFrame(bounds);
    backdrop.setImageScaling(NSImageScaling::ScaleAxesIndependently);
    backdrop.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    parent.addSubview_positioned_relativeTo(&backdrop, NSWindowOrderingMode::Below, None);
    Ok(())
}

/// Let Quartz handle source stride, byte order and display color profile. The
/// destination buffer must outlive the bitmap context that borrows it.
fn render(image: &CGImage, format: u32) -> Result<Vec<u8>, String> {
    let width = CGImage::width(Some(image));
    let height = CGImage::height(Some(image));
    let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }))
        .ok_or("无法创建截图色彩空间")?;
    let mut pixels = vec![0; width * height * 4];
    let context = unsafe {
        CGBitmapContextCreate(
            pixels.as_mut_ptr().cast(),
            width,
            height,
            8,
            width * 4,
            Some(&space),
            format,
        )
    }
    .ok_or("无法创建截图画布")?;
    let bounds = CGRect::new(CGPoint::ZERO, CGSize::new(width as f64, height as f64));
    CGContext::fill_rect(Some(&context), bounds);
    CGContext::draw_image(Some(&context), bounds, Some(image));
    drop(context);
    Ok(pixels)
}

pub(super) fn crop_rgba(image: &CGImage, rect: CropRect) -> Result<Vec<u8>, String> {
    let bounds = CGRect::new(
        CGPoint::new(rect.x as f64, rect.y as f64),
        CGSize::new(rect.width as f64, rect.height as f64),
    );
    let crop = CGImage::with_image_in_rect(Some(image), bounds).ok_or("无法裁剪截图")?;
    render(&crop, CGImageAlphaInfo::PremultipliedLast.0)
}

pub(super) fn mosaic_bmp(image: &CGImage) -> Result<Vec<u8>, String> {
    let bgra = render(
        image,
        CGImageByteOrderInfo::Order32Little.0 | CGImageAlphaInfo::PremultipliedFirst.0,
    )?;
    let mut bmp = bmp_skeleton(
        CGImage::width(Some(image)) as u32,
        CGImage::height(Some(image)) as u32,
    );
    bmp.extend_from_slice(&bgra);
    Ok(bmp)
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_core_graphics::CGBitmapContextCreateImage;

    #[test]
    fn appkit_uses_points_for_displays_above_and_left_of_main() {
        let main = appkit_frame((0, 0), (1512, 982), 982.0);
        assert_eq!(main.origin, CGPoint::ZERO);
        let left = appkit_frame((-1920, -98), (1920, 1080), 982.0);
        assert_eq!(left.origin, CGPoint::new(-1920.0, 0.0));
        let above = appkit_frame((0, -1080), (1920, 1080), 982.0);
        assert_eq!(above.origin, CGPoint::new(0.0, 982.0));
    }

    #[test]
    fn crop_and_mosaic_match_top_down_pixels_with_padded_rows() {
        let mut pixels: [u8; 24] = [
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 0, 0, 0, 0, 255, 255, 255, 255, 255, 255, 0, 0,
            0, 0,
        ];
        let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB })).unwrap();
        let context = unsafe {
            CGBitmapContextCreate(
                pixels.as_mut_ptr().cast(),
                2,
                2,
                8,
                12,
                Some(&space),
                CGImageAlphaInfo::PremultipliedLast.0,
            )
        }
        .unwrap();
        let image = CGBitmapContextCreateImage(Some(&context)).unwrap();
        let rect = CropRect {
            x: 0,
            y: 1,
            width: 1,
            height: 1,
        };
        assert_eq!(crop_rgba(&image, rect).unwrap(), [0, 0, 255, 255]);
        let bmp = mosaic_bmp(&image).unwrap();
        assert_eq!(&bmp[54..58], &[0, 0, 255, 255]);
        assert_eq!(
            super::super::crop_bgra(&bmp, 2, 2, rect).unwrap(),
            [0, 0, 255, 255]
        );
    }
}
