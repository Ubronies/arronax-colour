//! Собственный OLE IDropTarget: принимает файлы (CF_HDROP), картинки (PNG/CF_DIB)
//! и перетаскивание из браузеров (HTML Format / URL / text/uri-list).
#![cfg(windows)]

use crate::dropdata::{dib_to_bmp, resolve_drop};
use std::ffi::c_void;
use std::sync::mpsc::Sender;
use windows::core::{implement, Ref, Result as WinResult};
use windows::Win32::Foundation::{HGLOBAL, HWND, POINTL};
use windows::Win32::System::Com::{
    IDataObject, DATADIR_GET, DVASPECT_CONTENT, FORMATETC, STGMEDIUM, TYMED_HGLOBAL,
};
use windows::Win32::System::DataExchange::{GetClipboardFormatNameW, RegisterClipboardFormatW};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{
    IDropTarget, IDropTarget_Impl, RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop, DROPEFFECT,
    DROPEFFECT_COPY,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

#[derive(Debug, Clone)]
pub enum DropEvent {
    Hover(bool),
    Drop(crate::dropdata::DropContent),
}

#[implement(IDropTarget)]
struct Target {
    tx: Sender<DropEvent>,
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        _pdataobj: Ref<IDataObject>,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> WinResult<()> {
        unsafe { *pdweffect = DROPEFFECT_COPY };
        let _ = self.tx.send(DropEvent::Hover(true));
        Ok(())
    }

    fn DragOver(
        &self,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> WinResult<()> {
        unsafe { *pdweffect = DROPEFFECT_COPY };
        Ok(())
    }

    fn DragLeave(&self) -> WinResult<()> {
        let _ = self.tx.send(DropEvent::Hover(false));
        Ok(())
    }

    fn Drop(
        &self,
        pdataobj: Ref<IDataObject>,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> WinResult<()> {
        unsafe { *pdweffect = DROPEFFECT_COPY };
        let _ = self.tx.send(DropEvent::Hover(false));
        let content = match pdataobj.ok() {
            Ok(data) => parse_data_object(data),
            Err(_) => crate::dropdata::DropContent::Unsupported(String::new()),
        };
        let _ = self.tx.send(DropEvent::Drop(content));
        Ok(())
    }
}

/// Перехватывает OLE drop-target у окна (вместо cf_HDROP-обработчика winit).
/// Возвращает результат регистрации; вызывать после создания окна и инициализации OLE.
pub fn register(hwnd: isize, tx: Sender<DropEvent>) -> windows::core::Result<()> {
    let h = HWND(hwnd as *mut c_void);
    unsafe {
        let _ = RevokeDragDrop(h);
        let target: IDropTarget = Target { tx }.into();
        RegisterDragDrop(h, &target)
    }
}

fn clipboard_format(name: &str) -> u32 {
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe { RegisterClipboardFormatW(windows::core::PCWSTR(wide.as_ptr())) }
}

fn format_name(cf: u32) -> String {
    let mut buf = [0u16; 256];
    let len = unsafe { GetClipboardFormatNameW(cf, &mut buf) };
    if len > 0 {
        String::from_utf16_lossy(&buf[..len as usize])
    } else {
        format!("CF_{cf}")
    }
}

fn enumerate_formats(data: &IDataObject) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(en) = (unsafe { data.EnumFormatEtc(DATADIR_GET.0 as u32) }) else {
        return out;
    };
    for _ in 0..32 {
        let mut fmt = [FORMATETC::default()];
        let mut fetched = 0u32;
        let _ = unsafe { en.Next(&mut fmt, Some(&mut fetched)) };
        if fetched == 0 {
            break;
        }
        out.push(format_name(fmt[0].cfFormat as u32));
    }
    out
}

fn get_bytes(data: &IDataObject, cf: u32) -> Option<Vec<u8>> {
    let fmt = FORMATETC {
        cfFormat: cf as u16,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    };
    let mut medium: STGMEDIUM = unsafe { data.GetData(&fmt).ok()? };
    let hglobal = unsafe { medium.u.hGlobal };
    if hglobal.0.is_null() {
        unsafe { ReleaseStgMedium(&mut medium) };
        return None;
    }
    let ptr = unsafe { GlobalLock(hglobal) };
    if ptr.is_null() {
        unsafe { ReleaseStgMedium(&mut medium) };
        return None;
    }
    let size = unsafe { GlobalSize(hglobal) };
    let bytes = if size > 0 && size <= 64 * 1024 * 1024 {
        unsafe { std::slice::from_raw_parts(ptr as *const u8, size) }.to_vec()
    } else {
        Vec::new()
    };
    unsafe {
        let _ = GlobalUnlock(hglobal);
        ReleaseStgMedium(&mut medium);
    }
    (!bytes.is_empty()).then_some(bytes)
}

fn get_files(data: &IDataObject) -> Option<Vec<String>> {
    let fmt = FORMATETC {
        cfFormat: 15, // CF_HDROP
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    };
    let mut medium: STGMEDIUM = unsafe { data.GetData(&fmt).ok()? };
    let hglobal = unsafe { medium.u.hGlobal };
    let hdrop = HDROP(hglobal.0);
    let mut files = Vec::new();
    let count = unsafe { DragQueryFileW(hdrop, 0xFFFF_FFFF, None) };
    for i in 0..count {
        let len = unsafe { DragQueryFileW(hdrop, i, None) } as usize;
        if len == 0 {
            continue;
        }
        let mut buf = vec![0u16; len + 1];
        let got = unsafe { DragQueryFileW(hdrop, i, Some(&mut buf)) } as usize;
        if got > 0 {
            files.push(String::from_utf16_lossy(&buf[..got]));
        }
    }
    unsafe { ReleaseStgMedium(&mut medium) };
    Some(files)
}

fn utf16_string(bytes: &[u8]) -> Option<String> {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .take_while(|&u| u != 0)
        .collect();
    if units.is_empty() {
        None
    } else {
        Some(String::from_utf16_lossy(&units))
    }
}

fn parse_data_object(data: &IDataObject) -> crate::dropdata::DropContent {
    let formats = enumerate_formats(data);
    let files = get_files(data).unwrap_or_default();
    let mut image_bytes = None;
    if let Some(png) = get_bytes(data, clipboard_format("PNG")) {
        if png.starts_with(b"\x89PNG") {
            image_bytes = Some(png);
        }
    }
    if image_bytes.is_none() {
        if let Some(dib) = get_bytes(data, 8) {
            if let Some(bmp) = dib_to_bmp(&dib) {
                image_bytes = Some(bmp);
            }
        }
    }
    let html = get_bytes(data, clipboard_format("HTML Format"))
        .map(|b| String::from_utf8_lossy(&b).into_owned());
    let url = get_bytes(data, clipboard_format("UniformResourceLocatorW"))
        .and_then(|b| utf16_string(&b))
        .or_else(|| get_bytes(data, 13).and_then(|b| utf16_string(&b)));
    let text = get_bytes(data, clipboard_format("text/uri-list"))
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .or_else(|| {
            get_bytes(data, clipboard_format("text/plain"))
                .map(|b| String::from_utf8_lossy(&b).into_owned())
        });
    resolve_drop(
        files,
        image_bytes,
        html.as_deref(),
        url.as_deref(),
        text.as_deref(),
        &formats,
    )
}

#[allow(dead_code)]
fn _assert_hglobal(_: HGLOBAL) {}
