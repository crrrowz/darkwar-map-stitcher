use std::mem::size_of;
use std::time::Duration;

use mapstitch_core::{Error, Frame, Rect, Result, Size};
use windows::Graphics::Capture::{
    Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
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

pub(crate) fn drain_newest<T, E, F, C>(mut try_next: F, mut close_old: C) -> Option<T>
where
    F: FnMut() -> std::result::Result<T, E>,
    C: FnMut(T),
{
    let mut latest = None;
    while let Ok(next) = try_next() {
        if let Some(prev) = latest.replace(next) {
            close_old(prev);
        }
    }
    latest
}

pub(crate) fn pool_needs_recreate(current: (i32, i32), next: (i32, i32)) -> bool {
    current != next
}

pub(crate) struct WgcSession {
    hwnd: HWND,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    winrt_device: IDirect3DDevice,
    item: GraphicsCaptureItem,
    item_size: SizeInt32,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    staging: Option<(Size, ID3D11Texture2D)>,
    last_frame: Option<(Rect, Frame)>,
    _ro_guard: RoGuard,
}

impl Drop for WgcSession {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

impl WgcSession {
    fn open(hwnd: HWND) -> Result<Self> {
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
            windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>().map_err(
                |e| Error::Port(format!("IGraphicsCaptureItemInterop factory failed: {e}")),
            )?;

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
        let inspectable =
            unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi_device) }.map_err(|e| {
                Error::Port(format!("CreateDirect3D11DeviceFromDXGIDevice failed: {e}"))
            })?;
        let winrt_device: IDirect3DDevice = inspectable
            .cast()
            .map_err(|e| Error::Port(format!("IDirect3DDevice cast failed: {e}")))?;

        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &winrt_device,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            2,
            item_size,
        )
        .map_err(|e| Error::Port(format!("CreateFreeThreaded failed: {e}")))?;

        let session = pool
            .CreateCaptureSession(&item)
            .map_err(|e| Error::Port(format!("CreateCaptureSession failed: {e}")))?;
        let _ = session.SetIsBorderRequired(false);
        let _ = session.SetIsCursorCaptureEnabled(false);

        let wgc = Self {
            hwnd,
            device,
            context,
            winrt_device,
            item,
            item_size,
            pool,
            session,
            staging: None,
            last_frame: None,
            _ro_guard: ro_guard,
        };

        wgc.session
            .StartCapture()
            .map_err(|e| Error::Port(format!("StartCapture failed: {e}")))?;

        Ok(wgc)
    }

    fn drain_newest_frame(&self) -> Option<Direct3D11CaptureFrame> {
        drain_newest(
            || self.pool.TryGetNextFrame(),
            |old| {
                let _ = old.Close();
            },
        )
    }

    fn grab(&mut self, region: Rect) -> Result<Frame> {
        let current_size = self
            .item
            .Size()
            .map_err(|e| Error::Port(format!("GraphicsCaptureItem::Size failed: {e}")))?;
        if current_size.Width <= 0 || current_size.Height <= 0 {
            return Err(Error::Port("WGC item has empty size".into()));
        }
        if pool_needs_recreate(
            (self.item_size.Width, self.item_size.Height),
            (current_size.Width, current_size.Height),
        ) {
            self.pool
                .Recreate(
                    &self.winrt_device,
                    DirectXPixelFormat::B8G8R8A8UIntNormalized,
                    2,
                    current_size,
                )
                .map_err(|e| Error::Port(format!("WGC pool Recreate failed: {e}")))?;
            self.item_size = current_size;
            self.last_frame = None;
        }

        let mut frame = self.drain_newest_frame();
        if frame.is_none() {
            let can_reuse_last = self.last_frame.as_ref().is_some_and(|(r, _)| *r == region);
            let (attempts, step_ms) = if can_reuse_last { (7, 5) } else { (80, 10) };
            for _ in 0..attempts {
                std::thread::sleep(Duration::from_millis(step_ms));
                if let Some(f) = self.drain_newest_frame() {
                    frame = Some(f);
                    break;
                }
            }
        }

        let Some(frame) = frame else {
            if let Some((cached_region, cached_frame)) = &self.last_frame
                && *cached_region == region
            {
                return Ok(cached_frame.clone());
            }
            return Err(Error::Port("WGC timed out waiting for frame".into()));
        };

        let result = self.readback_frame(&frame, region);
        let _ = frame.Close();
        if let Ok(ref out) = result {
            self.last_frame = Some((region, out.clone()));
        }
        result
    }

    fn readback_frame(&mut self, frame: &Direct3D11CaptureFrame, region: Rect) -> Result<Frame> {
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

        let (win_x, win_y) = capture_origin_for_texture(self.hwnd, desc.Width, desc.Height)?;
        let mut client_tl = POINT { x: 0, y: 0 };
        // SAFETY: `self.hwnd` is valid.
        if !unsafe { ClientToScreen(self.hwnd, &mut client_tl) }.as_bool() {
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

        let staging = match &self.staging {
            Some((sz, tex)) if *sz == region.size => tex.clone(),
            _ => {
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
                let mut created: Option<ID3D11Texture2D> = None;
                // SAFETY: Creates a CPU-readable staging texture of `region.size`.
                unsafe {
                    self.device
                        .CreateTexture2D(&staging_desc, None, Some(&mut created))
                }
                .map_err(|e| Error::Port(format!("CreateTexture2D staging failed: {e}")))?;
                let tex = created.ok_or_else(|| Error::Port("staging texture was None".into()))?;
                self.staging = Some((region.size, tex.clone()));
                tex
            }
        };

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
            self.context
                .CopySubresourceRegion(&staging, 0, 0, 0, 0, &src_tex, 0, Some(&src_box));
        }

        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: Maps `staging` for CPU read access.
        unsafe {
            self.context
                .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
        }
        .map_err(|e| Error::Port(format!("D3D11 Map failed: {e}")))?;
        let _map_guard = MappedGuard {
            context: &self.context,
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

        Frame::new(region.size, row_bytes, pixels)
    }
}

pub(crate) fn grab_window_region_with_session(
    window_id: &str,
    region: Rect,
    session: &mut Option<WgcSession>,
) -> Result<Frame> {
    let hwnd = validated_live_hwnd(window_id)?;
    let client_size = hwnd_client_size(hwnd)?;
    validate_capture_region(client_size, region)?;

    let wgc_err = match grab_with_reused_wgc(hwnd, region, session) {
        Ok(frame) => return Ok(frame),
        Err(err) => err,
    };

    // Session may have gone stale (e.g., device lost or window recreated); reopen once.
    *session = None;
    let retry_err = match grab_with_reused_wgc(hwnd, region, session) {
        Ok(frame) => return Ok(frame),
        Err(err) => err,
    };
    *session = None;

    capture_print_window(hwnd, client_size, region).map_err(|pw_err| {
        Error::Port(format!(
            "capture failed (WGC: {wgc_err}; retry: {retry_err}; PrintWindow fallback: {pw_err})"
        ))
    })
}

fn grab_with_reused_wgc(
    hwnd: HWND,
    region: Rect,
    session: &mut Option<WgcSession>,
) -> Result<Frame> {
    if let Some(existing) = session.as_ref()
        && existing.hwnd != hwnd
    {
        *session = None;
    }
    if session.is_none() {
        *session = Some(WgcSession::open(hwnd)?);
    }
    session.as_mut().expect("session initialized").grab(region)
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

pub(crate) fn hwnd_client_size(hwnd: HWND) -> Result<Size> {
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

    #[test]
    fn drain_newest_discards_older_frames_and_keeps_latest() {
        let mut queue = std::collections::VecDeque::from([10u32, 20, 30]);
        let mut closed = Vec::new();
        let got = drain_newest(|| queue.pop_front().ok_or(()), |old| closed.push(old));
        assert_eq!(got, Some(30));
        assert_eq!(closed, vec![10, 20]);

        let mut empty = std::collections::VecDeque::<u32>::new();
        let mut closed_empty = Vec::new();
        assert_eq!(
            drain_newest(|| empty.pop_front().ok_or(()), |old| closed_empty.push(old)),
            None
        );
        assert!(closed_empty.is_empty());
    }

    #[test]
    fn detects_wgc_item_resize() {
        assert!(!pool_needs_recreate((900, 979), (900, 979)));
        assert!(pool_needs_recreate((900, 979), (901, 979)));
        assert!(pool_needs_recreate((900, 979), (900, 980)));
    }
}
