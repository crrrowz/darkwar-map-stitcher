use std::mem::size_of;
use std::time::Duration;

use mapstitch_core::{Error, Frame, Rect, Result, Size};
use windows::Graphics::Capture::{
    Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Foundation::{HMODULE, HWND, POINT, RECT, RPC_E_CHANGED_MODE};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BOX, D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, ClientToScreen, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, HDC, HGDIOBJ, ReleaseDC, SelectObject,
};
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PW_CLIENTONLY, PrintWindow};
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};
use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, GetWindowRect, IsIconic, IsWindow};
use windows::core::Interface;

use crate::window_list::parse_hwnd;

/// Validates that `region` is non-empty and lies completely inside `client_size` (`(0, 0)..client_size`).
pub(crate) fn validate_capture_region(client_size: Size, region: Rect) -> Result<()> {
    if region.is_empty() {
        return Err(Error::Invalid("capture region must not be empty".into()));
    }
    let bounds = Rect::new(0, 0, client_size.width, client_size.height);
    if !bounds.contains_rect(region) {
        return Err(Error::Invalid(format!(
            "capture region ({}, {}, {}x{}) is outside window client area ({}x{})",
            region.origin.x,
            region.origin.y,
            region.size.width,
            region.size.height,
            client_size.width,
            client_size.height
        )));
    }
    Ok(())
}

pub(crate) fn query_client_size(window_id: &str) -> Result<Size> {
    let hwnd = validated_live_hwnd(window_id)?;
    hwnd_client_size(hwnd)
}

pub(crate) fn grab_window_region(window_id: &str, region: Rect) -> Result<Frame> {
    let hwnd = validated_live_hwnd(window_id)?;
    let client_size = hwnd_client_size(hwnd)?;
    validate_capture_region(client_size, region)?;

    match capture_wgc(hwnd, region) {
        Ok(frame) => Ok(frame),
        Err(wgc_err) => capture_print_window(hwnd, client_size, region).map_err(|pw_err| {
            Error::Port(format!(
                "capture failed (WGC: {wgc_err}; PrintWindow fallback: {pw_err})"
            ))
        }),
    }
}

pub(crate) fn validated_live_hwnd(window_id: &str) -> Result<HWND> {
    let hwnd = parse_hwnd(window_id)?;
    // SAFETY: `IsWindow` safely checks whether `hwnd` currently refers to a window.
    if !unsafe { IsWindow(Some(hwnd)).as_bool() } {
        return Err(Error::Invalid(format!(
            "window {window_id} no longer exists"
        )));
    }
    // SAFETY: `IsIconic` queries minimized state on a valid window handle.
    if unsafe { IsIconic(hwnd).as_bool() } {
        return Err(Error::Invalid(format!(
            "window {window_id} is minimized; restore it before capturing"
        )));
    }
    Ok(hwnd)
}

fn hwnd_client_size(hwnd: HWND) -> Result<Size> {
    let mut rect = RECT::default();
    // SAFETY: `hwnd` is a verified window handle.
    unsafe { GetClientRect(hwnd, &mut rect) }
        .map_err(|e| Error::Port(format!("GetClientRect failed: {e}")))?;
    Ok(Size::new(
        rect.right.max(0) as u32,
        rect.bottom.max(0) as u32,
    ))
}

struct RoGuard(bool);
impl Drop for RoGuard {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: Matches a successful `RoInitialize` on this thread.
            unsafe { RoUninitialize() };
        }
    }
}

struct WgcCleanup {
    session: Option<GraphicsCaptureSession>,
    pool: Option<Direct3D11CaptureFramePool>,
}
impl Drop for WgcCleanup {
    fn drop(&mut self) {
        if let Some(session) = self.session.take() {
            let _ = session.Close();
        }
        if let Some(pool) = self.pool.take() {
            let _ = pool.Close();
        }
    }
}

struct MappedGuard<'a> {
    context: &'a ID3D11DeviceContext,
    resource: &'a ID3D11Texture2D,
}
impl Drop for MappedGuard<'_> {
    fn drop(&mut self) {
        // SAFETY: Matches a successful `ID3D11DeviceContext::Map` on `resource`.
        unsafe { self.context.Unmap(self.resource, 0) };
    }
}

fn capture_wgc(hwnd: HWND, region: Rect) -> Result<Frame> {
    let supported = GraphicsCaptureSession::IsSupported()
        .map_err(|e| Error::Port(format!("WGC IsSupported failed: {e}")))?;
    if !supported {
        return Err(Error::Port(
            "Windows Graphics Capture is not supported".into(),
        ));
    }

    // SAFETY: Initialize WinRT on this thread (or accept an already-initialized apartment).
    let ro_guard = match unsafe { RoInitialize(RO_INIT_MULTITHREADED) } {
        Ok(()) => RoGuard(true),
        Err(e) if e.code() == RPC_E_CHANGED_MODE => RoGuard(false),
        Err(e) => return Err(Error::Port(format!("RoInitialize failed: {e}"))),
    };

    let interop: IGraphicsCaptureItemInterop =
        windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
            .map_err(|e| Error::Port(format!("IGraphicsCaptureItemInterop factory failed: {e}")))?;

    // SAFETY: `hwnd` is a valid non-minimized window handle.
    let item: GraphicsCaptureItem = unsafe { interop.CreateForWindow(hwnd) }
        .map_err(|e| Error::Port(format!("CreateForWindow failed: {e}")))?;
    let item_size = item
        .Size()
        .map_err(|e| Error::Port(format!("GraphicsCaptureItem::Size failed: {e}")))?;
    if item_size.Width <= 0 || item_size.Height <= 0 {
        return Err(Error::Port("WGC item has empty size".into()));
    }

    let (device, context) = create_d3d11_device()?;
    let dxgi_device: IDXGIDevice = device
        .cast()
        .map_err(|e| Error::Port(format!("IDXGIDevice cast failed: {e}")))?;
    // SAFETY: `dxgi_device` is a valid D3D11 DXGI device.
    let inspectable = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi_device) }
        .map_err(|e| Error::Port(format!("CreateDirect3D11DeviceFromDXGIDevice failed: {e}")))?;
    let winrt_device: IDirect3DDevice = inspectable
        .cast()
        .map_err(|e| Error::Port(format!("IDirect3DDevice cast failed: {e}")))?;

    let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
        &winrt_device,
        DirectXPixelFormat::B8G8R8A8UIntNormalized,
        1,
        item_size,
    )
    .map_err(|e| Error::Port(format!("CreateFreeThreaded failed: {e}")))?;

    let session = pool
        .CreateCaptureSession(&item)
        .map_err(|e| Error::Port(format!("CreateCaptureSession failed: {e}")))?;
    let _ = session.SetIsBorderRequired(false);
    let _ = session.SetIsCursorCaptureEnabled(false);

    let mut cleanup = WgcCleanup {
        session: Some(session.clone()),
        pool: Some(pool.clone()),
    };

    session
        .StartCapture()
        .map_err(|e| Error::Port(format!("StartCapture failed: {e}")))?;

    let frame = {
        let mut got = None;
        for _ in 0..80 {
            if let Ok(f) = pool.TryGetNextFrame() {
                got = Some(f);
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        got.ok_or_else(|| Error::Port("WGC timed out waiting for frame".into()))?
    };

    let surface = frame
        .Surface()
        .map_err(|e| Error::Port(format!("WGC frame Surface failed: {e}")))?;
    let access: IDirect3DDxgiInterfaceAccess = surface
        .cast()
        .map_err(|e| Error::Port(format!("IDirect3DDxgiInterfaceAccess cast failed: {e}")))?;
    // SAFETY: Retrieves the underlying D3D11 texture from the WinRT capture surface.
    let src_tex: ID3D11Texture2D = unsafe { access.GetInterface() }
        .map_err(|e| Error::Port(format!("GetInterface<ID3D11Texture2D> failed: {e}")))?;

    let mut desc = D3D11_TEXTURE2D_DESC::default();
    // SAFETY: Valid `ID3D11Texture2D`.
    unsafe { src_tex.GetDesc(&mut desc) };

    let (win_x, win_y) = capture_origin_for_texture(hwnd, desc.Width, desc.Height)?;
    let mut client_tl = POINT { x: 0, y: 0 };
    // SAFETY: `hwnd` is valid.
    if !unsafe { ClientToScreen(hwnd, &mut client_tl) }.as_bool() {
        return Err(Error::Port("ClientToScreen failed".into()));
    }

    let src_x = (client_tl.x - win_x) + region.origin.x;
    let src_y = (client_tl.y - win_y) + region.origin.y;
    if src_x < 0
        || src_y < 0
        || (src_x as u32) + region.size.width > desc.Width
        || (src_y as u32) + region.size.height > desc.Height
    {
        return Err(Error::Port(
            "WGC texture bounds do not contain the requested client region".into(),
        ));
    }

    let staging_desc = D3D11_TEXTURE2D_DESC {
        Width: region.size.width,
        Height: region.size.height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_STAGING,
        BindFlags: 0,
        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
        MiscFlags: 0,
    };

    let mut staging: Option<ID3D11Texture2D> = None;
    // SAFETY: Creates a CPU-readable staging texture of `region.size`.
    unsafe { device.CreateTexture2D(&staging_desc, None, Some(&mut staging)) }
        .map_err(|e| Error::Port(format!("CreateTexture2D staging failed: {e}")))?;
    let staging = staging.ok_or_else(|| Error::Port("staging texture was None".into()))?;

    let src_box = D3D11_BOX {
        left: src_x as u32,
        top: src_y as u32,
        front: 0,
        right: src_x as u32 + region.size.width,
        bottom: src_y as u32 + region.size.height,
        back: 1,
    };
    // SAFETY: Copies the validated sub-box from `src_tex` into `staging`.
    unsafe {
        context.CopySubresourceRegion(&staging, 0, 0, 0, 0, &src_tex, 0, Some(&src_box));
    }

    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    // SAFETY: Maps `staging` for CPU read access.
    unsafe { context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped)) }
        .map_err(|e| Error::Port(format!("D3D11 Map failed: {e}")))?;
    let _map_guard = MappedGuard {
        context: &context,
        resource: &staging,
    };

    let pitch = mapped.RowPitch as usize;
    let row_bytes = region.size.width as usize * Frame::BYTES_PER_PIXEL;
    if pitch < row_bytes || mapped.pData.is_null() {
        return Err(Error::Port("invalid mapped D3D11 row pitch".into()));
    }

    let height = region.size.height as usize;
    let mut pixels = vec![0u8; row_bytes * height];
    let src_base = mapped.pData as *const u8;
    for y in 0..height {
        // SAFETY: `y * pitch + row_bytes` lies within the mapped staging surface.
        let src_row = unsafe { std::slice::from_raw_parts(src_base.add(y * pitch), row_bytes) };
        let dst_start = y * row_bytes;
        pixels[dst_start..dst_start + row_bytes].copy_from_slice(src_row);
    }

    drop(_map_guard);
    let _ = frame.Close();
    drop(cleanup.session.take().map(|s| s.Close()));
    drop(cleanup.pool.take().map(|p| p.Close()));
    drop(ro_guard);

    Frame::new(region.size, row_bytes, pixels)
}

fn create_d3d11_device() -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    for driver in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
        let mut device: Option<ID3D11Device> = None;
        let mut context: Option<ID3D11DeviceContext> = None;
        // SAFETY: Standard D3D11 device creation with BGRA support.
        let res = unsafe {
            D3D11CreateDevice(
                None,
                driver,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&[D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
        };
        if res.is_ok()
            && let (Some(d), Some(c)) = (device, context)
        {
            return Ok((d, c));
        }
    }
    Err(Error::Port(
        "D3D11CreateDevice failed for hardware and WARP".into(),
    ))
}

fn capture_origin_for_texture(hwnd: HWND, tex_w: u32, tex_h: u32) -> Result<(i32, i32)> {
    let mut dwm_rect = RECT::default();
    // SAFETY: `hwnd` is valid.
    let dwm_ok = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut dwm_rect as *mut RECT as *mut core::ffi::c_void,
            size_of::<RECT>() as u32,
        )
    }
    .is_ok();

    let mut win_rect = RECT::default();
    // SAFETY: `hwnd` is valid.
    let win_ok = unsafe { GetWindowRect(hwnd, &mut win_rect) }.is_ok();

    if dwm_ok {
        let dw = (dwm_rect.right - dwm_rect.left).abs();
        let dh = (dwm_rect.bottom - dwm_rect.top).abs();
        if (tex_w as i32 - dw).abs() <= 4 && (tex_h as i32 - dh).abs() <= 4 {
            return Ok((dwm_rect.left, dwm_rect.top));
        }
    }
    if win_ok {
        let ww = (win_rect.right - win_rect.left).abs();
        let wh = (win_rect.bottom - win_rect.top).abs();
        if (tex_w as i32 - ww).abs() <= 4 && (tex_h as i32 - wh).abs() <= 4 {
            return Ok((win_rect.left, win_rect.top));
        }
    }
    Err(Error::Port(
        "WGC texture size did not match window frame bounds".into(),
    ))
}

struct GdiCaptureTarget {
    screen_dc: HDC,
    mem_dc: HDC,
    bitmap: HGDIOBJ,
    prev_obj: HGDIOBJ,
    bits: *const u8,
}

impl Drop for GdiCaptureTarget {
    fn drop(&mut self) {
        // SAFETY: Releases GDI objects acquired in `capture_print_window_surface`.
        unsafe {
            let _ = SelectObject(self.mem_dc, self.prev_obj);
            let _ = DeleteObject(self.bitmap);
            let _ = DeleteDC(self.mem_dc);
            let _ = ReleaseDC(None, self.screen_dc);
        }
    }
}

/// Win32 `PW_RENDERFULLCONTENT` (0x2) flag for `PrintWindow` (renders DComp/DirectX content).
const PW_RENDERFULLCONTENT: PRINT_WINDOW_FLAGS = PRINT_WINDOW_FLAGS(0x0000_0002);

fn capture_print_window(hwnd: HWND, client_size: Size, region: Rect) -> Result<Frame> {
    // First try client-only PrintWindow with PW_RENDERFULLCONTENT.
    let client_and_full = PRINT_WINDOW_FLAGS(PW_CLIENTONLY.0 | PW_RENDERFULLCONTENT.0);
    if let Ok(frame) = print_window_crop(hwnd, client_size, region, 0, 0, client_and_full) {
        return Ok(frame);
    }

    // Fallback: full window PrintWindow with PW_RENDERFULLCONTENT, then crop client region.
    let mut win_rect = RECT::default();
    // SAFETY: `hwnd` is valid.
    unsafe { GetWindowRect(hwnd, &mut win_rect) }
        .map_err(|e| Error::Port(format!("GetWindowRect failed: {e}")))?;
    let mut client_tl = POINT { x: 0, y: 0 };
    // SAFETY: `hwnd` is valid.
    if !unsafe { ClientToScreen(hwnd, &mut client_tl) }.as_bool() {
        return Err(Error::Port("ClientToScreen failed".into()));
    }
    let full_size = Size::new(
        (win_rect.right - win_rect.left).max(0) as u32,
        (win_rect.bottom - win_rect.top).max(0) as u32,
    );
    let offset_x = client_tl.x - win_rect.left;
    let offset_y = client_tl.y - win_rect.top;
    print_window_crop(
        hwnd,
        full_size,
        region,
        offset_x,
        offset_y,
        PW_RENDERFULLCONTENT,
    )
}

fn print_window_crop(
    hwnd: HWND,
    surface_size: Size,
    region: Rect,
    offset_x: i32,
    offset_y: i32,
    flags: PRINT_WINDOW_FLAGS,
) -> Result<Frame> {
    if surface_size.is_empty() {
        return Err(Error::Port("PrintWindow surface size is empty".into()));
    }
    let crop_x = offset_x + region.origin.x;
    let crop_y = offset_y + region.origin.y;
    if crop_x < 0
        || crop_y < 0
        || (crop_x as u32) + region.size.width > surface_size.width
        || (crop_y as u32) + region.size.height > surface_size.height
    {
        return Err(Error::Port(
            "PrintWindow surface does not cover region".into(),
        ));
    }

    // SAFETY: Creates a top-down 32-bit BGRA DIB section and renders the window into it.
    unsafe {
        let screen_dc = GetDC(None);
        if screen_dc.is_invalid() {
            return Err(Error::Port("GetDC(None) failed".into()));
        }
        let mem_dc = CreateCompatibleDC(Some(screen_dc));
        if mem_dc.is_invalid() {
            let _ = ReleaseDC(None, screen_dc);
            return Err(Error::Port("CreateCompatibleDC failed".into()));
        }

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: surface_size.width as i32,
                biHeight: -(surface_size.height as i32), // negative = top-down BGRA
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut bits_ptr: *mut core::ffi::c_void = core::ptr::null_mut();
        let hbm = CreateDIBSection(Some(mem_dc), &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0)
            .map_err(|e| {
                let _ = DeleteDC(mem_dc);
                let _ = ReleaseDC(None, screen_dc);
                Error::Port(format!("CreateDIBSection failed: {e}"))
            })?;
        if bits_ptr.is_null() {
            let _ = DeleteObject(hbm.into());
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(None, screen_dc);
            return Err(Error::Port("CreateDIBSection returned null buffer".into()));
        }

        let prev_obj = SelectObject(mem_dc, hbm.into());
        let guard = GdiCaptureTarget {
            screen_dc,
            mem_dc,
            bitmap: hbm.into(),
            prev_obj,
            bits: bits_ptr as *const u8,
        };

        if !PrintWindow(hwnd, mem_dc, flags).as_bool() {
            return Err(Error::Port("PrintWindow returned false".into()));
        }

        let src_stride = surface_size.width as usize * Frame::BYTES_PER_PIXEL;
        let dst_row_bytes = region.size.width as usize * Frame::BYTES_PER_PIXEL;
        let height = region.size.height as usize;
        let mut pixels = vec![0u8; dst_row_bytes * height];
        let x_byte = crop_x as usize * Frame::BYTES_PER_PIXEL;

        for y in 0..height {
            let src_off = (crop_y as usize + y) * src_stride + x_byte;
            let src_row = std::slice::from_raw_parts(guard.bits.add(src_off), dst_row_bytes);
            let dst_off = y * dst_row_bytes;
            pixels[dst_off..dst_off + dst_row_bytes].copy_from_slice(src_row);
        }

        Frame::new(region.size, dst_row_bytes, pixels)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_empty_or_out_of_bounds_region() {
        let client = Size::new(1280, 720);

        // Empty regions
        assert!(matches!(
            validate_capture_region(client, Rect::new(0, 0, 0, 100)),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            validate_capture_region(client, Rect::new(0, 0, 100, 0)),
            Err(Error::Invalid(_))
        ));

        // Negative origin
        assert!(matches!(
            validate_capture_region(client, Rect::new(-1, 0, 100, 100)),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            validate_capture_region(client, Rect::new(0, -5, 100, 100)),
            Err(Error::Invalid(_))
        ));

        // Exceeds right or bottom edge
        assert!(matches!(
            validate_capture_region(client, Rect::new(1200, 0, 100, 100)),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            validate_capture_region(client, Rect::new(0, 700, 100, 30)),
            Err(Error::Invalid(_))
        ));

        // Empty client size
        assert!(matches!(
            validate_capture_region(Size::new(0, 0), Rect::new(0, 0, 1, 1)),
            Err(Error::Invalid(_))
        ));
    }

    #[test]
    fn accepts_valid_client_subregion_and_full_client() {
        let client = Size::new(1280, 720);
        assert!(validate_capture_region(client, Rect::new(0, 0, 1280, 720)).is_ok());
        assert!(validate_capture_region(client, Rect::new(100, 50, 800, 600)).is_ok());
    }
}
