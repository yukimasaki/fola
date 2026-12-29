// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! PDF pages for the preview pane and Quick Look, rendered by Windows itself (`Windows.Data.Pdf`,
//! built into Windows 10 and 11). Keep the renderer and its Direct3D resources scoped to a
//! background call. The stream API can retain a device until DLL detach, when releasing the
//! last DXGI object can raise a fatal 0x87a exception even on a normal process exit.

use std::path::Path;
use std::sync::OnceLock;

use arke_core::thumbs::Thumbnail;
use windows::Data::Pdf::{PdfDocument, PdfPage};
use windows::Storage::StorageFile;
use windows::Win32::Foundation::{HMODULE, POINT};
use windows::Win32::Graphics::Direct2D::Common::D2D_COLOR_F;
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_CPU_ACCESS_READ,
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Device,
    ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{IDXGIDevice, IDXGISurface};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::WinRT::Pdf::{PDF_RENDER_PARAMS, PFN_PDF_CREATE_RENDERER};
use windows::core::{HSTRING, Interface, s, w};

use crate::error::PlatformError;
use crate::types::PdfRender;
use crate::windows::dll::system_dll;

/// Largest side rendered, whatever the caller asks for (a 4K Quick Look at 200 % stays sane).
const MAX_SIDE: u32 = 4096;

/// Pixel size that fits a `page_w` × `page_h` page (any unit) inside `max`, keeping its aspect
/// ratio. Never 0, never past [`MAX_SIDE`].
pub(crate) fn fit_page(page_w: f32, page_h: f32, max: (u32, u32)) -> (u32, u32) {
    let (mw, mh) = (
        max.0.clamp(1, MAX_SIDE) as f32,
        max.1.clamp(1, MAX_SIDE) as f32,
    );
    let (pw, ph) = (page_w.max(1.), page_h.max(1.));
    let scale = (mw / pw).min(mh / ph);
    let side = |v: f32| ((v * scale).round() as u32).clamp(1, MAX_SIDE);
    (side(pw), side(ph))
}

/// Renders one page. Opens the file through the Storage API, so it must be local content (the
/// caller skips cloud placeholders).
pub fn render_page(path: &Path, page: u32, max: (u32, u32)) -> Result<PdfRender, PlatformError> {
    // SAFETY: this background thread's own COM init; CoUninitialize only on success.
    let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let result = render(path, page, max);
    if com.is_ok() {
        // SAFETY: pairs with the successful CoInitializeEx above.
        unsafe { CoUninitialize() };
    }
    result
}

fn render(path: &Path, page: u32, max: (u32, u32)) -> Result<PdfRender, PlatformError> {
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path.as_os_str()))?.join()?;
    let document = PdfDocument::LoadFromFileAsync(&file)?.join()?;
    let pages = document.PageCount()?;
    if pages == 0 {
        return Err(PlatformError::Unsupported);
    }
    let pdf_page = document.GetPage(page.min(pages - 1))?;
    // Size in device-independent pixels, already rotated
    let size = pdf_page.Size()?;
    let (width, height) = fit_page(size.Width, size.Height, max);
    let image = render_surface(&pdf_page, width, height);
    let _ = pdf_page.Close();
    Ok(PdfRender {
        pages,
        image: image?,
    })
}

/// Look up the export only once a PDF has actually been opened. The PDF component can be
/// absent on stripped-down systems: a static import would keep the entire app from starting.
fn renderer_entry() -> PFN_PDF_CREATE_RENDERER {
    static CALL: OnceLock<PFN_PDF_CREATE_RENDERER> = OnceLock::new();
    *CALL.get_or_init(|| {
        if !system_dll("windows.data.pdf.dll") {
            return None;
        }
        // SAFETY: system_dll retains the System32 module for the lifetime of the process.
        let module = unsafe { GetModuleHandleW(w!("Windows.Data.Pdf.dll")) }.ok()?;
        // SAFETY: NUL-terminated export name in the loaded module.
        let entry = unsafe { GetProcAddress(module, s!("PdfCreateRenderer")) };
        // SAFETY: the exact signature in windows.data.pdf.interop.h, including a missing export.
        unsafe { std::mem::transmute::<_, PFN_PDF_CREATE_RENDERER>(entry) }
    })
}

/// WARP works without a display adapter and lets the same path run on remote desktops.
/// A private context is never passed between workers or kept alive across shutdown.
fn device() -> Result<(ID3D11Device, ID3D11DeviceContext), PlatformError> {
    if !system_dll("d3d11.dll") {
        return Err(PlatformError::Unsupported);
    }
    let create = |driver| {
        let (mut device, mut context) = (None, None);
        // SAFETY: default adapter and feature levels. The two out pointers are live locals.
        unsafe {
            D3D11CreateDevice(
                None,
                driver,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&raw mut device),
                None,
                Some(&raw mut context),
            )?;
        }
        device.zip(context).ok_or(PlatformError::Unsupported)
    };
    create(D3D_DRIVER_TYPE_WARP).or_else(|_| create(D3D_DRIVER_TYPE_HARDWARE))
}

fn texture(
    device: &ID3D11Device,
    desc: &D3D11_TEXTURE2D_DESC,
) -> Result<ID3D11Texture2D, PlatformError> {
    let mut result = None;
    // SAFETY: one non-immutable surface with no initial data and a valid out pointer.
    unsafe { device.CreateTexture2D(desc, None, Some(&raw mut result))? };
    result.ok_or(PlatformError::Unsupported)
}

fn render_surface(page: &PdfPage, width: u32, height: u32) -> Result<Thumbnail, PlatformError> {
    let create = renderer_entry().ok_or(PlatformError::Unsupported)?;
    let (device, context) = device()?;
    let dxgi: IDXGIDevice = device.cast()?;
    let mut renderer = None;
    // SAFETY: dxgi is alive for the call and renderer is an empty COM out parameter.
    unsafe { create((&dxgi).into(), (&mut renderer).into()).ok()? };
    let renderer = renderer.ok_or(PlatformError::Unsupported)?;
    let draw = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
        ..Default::default()
    };
    let target = texture(&device, &draw)?;
    let params = PDF_RENDER_PARAMS {
        DestinationWidth: width,
        DestinationHeight: height,
        BackgroundColor: D2D_COLOR_F {
            r: 1.,
            g: 1.,
            b: 1.,
            a: 1.,
        },
        ..Default::default()
    };
    let surface: IDXGISurface = target.cast()?;
    // SAFETY: the page and surface live through the call, the full page fits at (0,0).
    unsafe {
        renderer.RenderPageToSurface(page, &surface, POINT::default(), Some(&raw const params))?;
    }
    let read = texture(
        &device,
        &D3D11_TEXTURE2D_DESC {
            BindFlags: 0,
            Usage: D3D11_USAGE_STAGING,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            ..draw
        },
    )?;
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    // SAFETY: distinct textures of equal size and format on the same device.
    unsafe { context.CopyResource(&read, &target) };
    // SAFETY: subresource 0 exists and the destination was created for CPU readback.
    // Map waits for CopyResource to finish.
    unsafe { context.Map(&read, 0, D3D11_MAP_READ, 0, Some(&raw mut mapped))? };
    let row = width as usize * 4;
    let pitch = mapped.RowPitch as usize;
    let mut rgba = Vec::with_capacity(row * height as usize);
    if !mapped.pData.is_null() && pitch >= row {
        for y in 0..height as usize {
            let src = mapped.pData.cast::<u8>().wrapping_add(y * pitch);
            // SAFETY: read only the pixels in each mapped row, excluding alignment padding.
            // fit_page bounds both dimensions to 4096, and the map stays live until Unmap.
            let pixels = unsafe { std::slice::from_raw_parts(src, row) };
            rgba.extend_from_slice(pixels);
        }
    }
    // SAFETY: this pairs with the successful Map above, after all borrows have ended.
    unsafe { context.Unmap(&read, 0) };
    if rgba.is_empty() {
        return Err(PlatformError::Unsupported);
    }
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Ok(Thumbnail {
        width,
        height,
        rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_fit_the_box() {
        // A4 portrait into a wide box: height-bound.
        assert_eq!(fit_page(595., 842., (1000, 500)), (353, 500));
        // Landscape into a tall box: width-bound.
        assert_eq!(fit_page(842., 595., (400, 1000)), (400, 283));
        // Degenerate input still gives a drawable size, capped at the max side.
        assert_eq!(fit_page(0., 0., (0, 0)), (1, 1));
        assert_eq!(fit_page(10., 20., (100_000, 100_000)), (2048, MAX_SIDE));
    }

    /// A minimal two-page PDF with a correct cross-reference table.
    fn tiny_pdf() -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 200] /Contents 5 0 R >>",
            "<< /Length 51 >>\nstream\n1 0 0 rg 0 0 50 200 re f 0 0 1 rg 50 0 50 200 re f\nendstream",
        ];
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (ix, body) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", ix + 1).as_bytes());
        }
        let xref = out.len();
        out.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
        );
        for offset in offsets {
            out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                objects.len() + 1
            )
            .as_bytes(),
        );
        out
    }

    /// The real Windows renderer, on a file in the temp folder.
    #[test]
    fn renders_pages_with_windows() {
        let tmp_dir = tempfile::tempdir().unwrap();
        let dir = tmp_dir.path().to_path_buf();
        let path = dir.join("two pages.pdf");
        std::fs::write(&path, tiny_pdf()).unwrap();
        let first = render_page(&path, 0, (400, 400)).unwrap();
        assert_eq!(first.pages, 2);
        assert_eq!((first.image.width, first.image.height), (400, 200));
        assert_eq!(first.image.rgba.len(), 400 * 200 * 4);
        // Blank page: white
        assert_eq!(&first.image.rgba[..4], &[255, 255, 255, 255]);
        let second = render_page(&path, 1, (400, 400)).unwrap();
        assert_eq!((second.image.width, second.image.height), (200, 400));
        // Colour channels and scanline padding both matter on the readback path.
        assert_eq!(second.image.rgba.len(), 200 * 400 * 4);
        let sample = |x: usize, y: usize| {
            let i = (200 * y + x) * 4;
            &second.image.rgba[i..i + 4]
        };
        for y in [4, 151, 389] {
            assert_eq!(sample(25, y), [255, 0, 0, 255]);
            assert_eq!(sample(175, y), [0, 0, 255, 255]);
        }
        // Past the end: the last page
        let past = render_page(&path, 9, (400, 400)).unwrap();
        assert_eq!((past.image.width, past.image.height), (200, 400));
        // Not a PDF: an error, not a panic
        std::fs::write(dir.join("bad.pdf"), b"not a pdf").unwrap();
        assert!(render_page(&dir.join("bad.pdf"), 0, (100, 100)).is_err());
    }

    // A successful render alone cannot catch the DXGI exception at process detach. Keep
    // the regular test too, so failures in the actual rendering have a direct diagnostic.
    #[test]
    fn pdf_renderer_allows_clean_process_exit() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "windows::pdf::tests::renders_pages_with_windows"])
            .output()
            .unwrap();
        assert!(
            output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
            "render worker failed on exit: {output:?}"
        );
    }
}
