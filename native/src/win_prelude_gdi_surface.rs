//! Curated Win32 `gdi_surface` subset for high-fanout host modules.
#![allow(unused_imports)]
pub(crate) use windows::Win32::Graphics::Gdi::{
    BeginPaint, ClientToScreen, CreateBitmap, CreateCompatibleDC, CreateDIBSection, CreateRectRgn,
    DeleteDC, DeleteObject, EndPaint, GetBkColor, GetObjectW, GetPixel, GetRgnBox, GetStockObject,
    GetTextColor, GetUpdateRect, GetWindowRgn, InvalidateRect, MapWindowPoints, PtInRegion,
    ScreenToClient, SelectObject, ValidateRect, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DEFAULT_GUI_FONT, DIB_RGB_COLORS, GDI_REGION_TYPE, HDC, HGDIOBJ, LOGFONTW, NULLREGION,
    PAINTSTRUCT, RGN_ERROR,
};
