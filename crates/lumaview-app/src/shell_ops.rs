use anyhow::{Context, Result};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, GetSaveFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR,
    OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows::Win32::UI::Shell::{
    FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING,
    ILCreateFromPathW, ILFree, SHFILEOPSTRUCTW, SHFileOperationW, SHOpenFolderAndSelectItems,
    ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_SETDESKWALLPAPER, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE, SW_SHOW, SystemParametersInfoW,
};
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

pub fn save_file_dialog(hwnd: HWND, source: &Path) -> Option<PathBuf> {
    let mut file_buf = vec![0u16; 1024];
    let stem = source
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("edited");
    let default_name = format!("{stem}_edited.png");
    let def_wide: Vec<u16> = default_name.encode_utf16().collect();
    let copy_len = def_wide.len().min(file_buf.len() - 1);
    file_buf[..copy_len].copy_from_slice(&def_wide[..copy_len]);

    let filter: Vec<u16> =
        "PNG 无损图片 (*.png)\0*.png\0JPEG 压缩图片 (*.jpg)\0*.jpg;*.jpeg\0WebP 图片 (*.webp)\0*.webp\0BMP 位图 (*.bmp)\0*.bmp\0\0"
            .encode_utf16()
            .collect();
    let def_ext: Vec<u16> = "png\0".encode_utf16().collect();

    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(file_buf.as_mut_ptr()),
        nMaxFile: file_buf.len() as u32,
        lpstrDefExt: PCWSTR(def_ext.as_ptr()),
        // The viewer confirms replacement after the picker returns.
        Flags: OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_PATHMUSTEXIST,
        ..Default::default()
    };

    unsafe {
        if GetSaveFileNameW(&mut ofn).as_bool() {
            let end = file_buf.iter().position(|&c| c == 0).unwrap_or(0);
            let s = String::from_utf16_lossy(&file_buf[..end]);
            if !s.is_empty() {
                return Some(PathBuf::from(s));
            }
        }
    }
    None
}

pub fn open_file_dialog(hwnd: HWND) -> Option<PathBuf> {
    let mut file_buf = vec![0u16; 1024];
    let filter: Vec<u16> =
        "图片文件 (*.jpg;*.png;*.webp;*.gif;*.svg;*.bmp;*.ico;*.tif)\0*.jpg;*.jpeg;*.png;*.webp;*.gif;*.svg;*.svgz;*.bmp;*.ico;*.tif;*.tiff;*.tga;*.qoi;*.heic;*.avif;*.heif;*.jpe;*.dng;*.jxr;*.wdp;*.hdp\0所有文件 (*.*)\0*.*\0\0"
            .encode_utf16()
            .collect();

    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(file_buf.as_mut_ptr()),
        nMaxFile: file_buf.len() as u32,
        Flags: OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST,
        ..Default::default()
    };

    unsafe {
        if GetOpenFileNameW(&mut ofn).as_bool() {
            let end = file_buf.iter().position(|&c| c == 0).unwrap_or(0);
            let s = String::from_utf16_lossy(&file_buf[..end]);
            if !s.is_empty() {
                return Some(PathBuf::from(s));
            }
        }
    }
    None
}

pub fn open_shell_target(hwnd: HWND, target: &str) {
    unsafe {
        let _ = ShellExecuteW(
            Some(hwnd),
            w!("open"),
            &HSTRING::from(target),
            None,
            None,
            SW_SHOW,
        );
    }
}

pub fn reveal_in_explorer(path: &Path) -> Result<()> {
    let wide = HSTRING::from(path.as_os_str());
    unsafe {
        let pidl = ILCreateFromPathW(PCWSTR(wide.as_ptr()));
        if pidl.is_null() {
            anyhow::bail!("无法定位文件");
        }
        let res = SHOpenFolderAndSelectItems(pidl, None, 0);
        ILFree(Some(pidl));
        res.context("打开资源管理器失败")?;
    }
    Ok(())
}

/// Called after in-app confirmation. Never auto-accept a permanent deletion.
pub fn move_to_recycle_bin(hwnd: HWND, path: &Path) -> Result<()> {
    let path = std::path::absolute(path)?;
    anyhow::ensure!(path.is_file(), "找不到要移至回收站的文件");
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    wide.push(0);
    wide.push(0); // double-null terminated

    let flags =
        FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING | FOF_SILENT | FOF_NOERRORUI;

    let mut op = SHFILEOPSTRUCTW {
        hwnd,
        wFunc: FO_DELETE,
        pFrom: PCWSTR(wide.as_ptr()),
        pTo: PCWSTR::null(),
        fFlags: flags.0 as u16,
        ..Default::default()
    };

    let code = unsafe { SHFileOperationW(&mut op) };
    if code != 0 || op.fAnyOperationsAborted.as_bool() {
        anyhow::bail!("已取消或无法移至回收站");
    }
    Ok(())
}

pub fn set_desktop_wallpaper(path: &Path) -> Result<()> {
    let mut wide: Vec<u16> = path.as_os_str().to_string_lossy().encode_utf16().collect();
    wide.push(0);
    unsafe {
        SystemParametersInfoW(
            SPI_SETDESKWALLPAPER,
            0,
            Some(wide.as_mut_ptr() as *mut std::ffi::c_void),
            SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
        )
        .context("设置桌面壁纸失败")?;
    }
    Ok(())
}

pub fn copy_text_to_clipboard(hwnd: HWND, text: &str) -> Result<()> {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let byte_len = wide.len() * std::mem::size_of::<u16>();
    unsafe {
        let hmem = GlobalAlloc(GMEM_MOVEABLE, byte_len).context("GlobalAlloc failed")?;
        let ptr = GlobalLock(hmem) as *mut u16;
        if ptr.is_null() {
            anyhow::bail!("GlobalLock failed");
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
        let _ = GlobalUnlock(hmem);

        OpenClipboard(Some(hwnd)).context("OpenClipboard failed")?;
        let _ = EmptyClipboard();
        let res = SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(hmem.0)));
        let _ = CloseClipboard();
        res.context("SetClipboardData failed")?;
    }
    Ok(())
}

pub fn read_clipboard_text(hwnd: HWND) -> Option<String> {
    unsafe {
        OpenClipboard(Some(hwnd)).ok()?;
        let out = (|| -> Option<String> {
            let handle = GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?;
            let hmem = windows::Win32::Foundation::HGLOBAL(handle.0);
            let ptr = GlobalLock(hmem) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let mut len = 0usize;
            while *ptr.add(len) != 0 && len < 8192 {
                len += 1;
            }
            let s = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
            let _ = GlobalUnlock(hmem);
            Some(s)
        })();
        let _ = CloseClipboard();
        out
    }
}

use windows::Win32::UI::Shell::IFileOpenDialog;

fn with_export_picker<T>(
    folder: bool,
    callback: impl FnOnce(&IFileOpenDialog) -> Result<T>,
) -> Result<T> {
    use windows::Win32::{
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
            CoUninitialize,
        },
        UI::Shell::{
            Common::COMDLG_FILTERSPEC, FOS_ALLOWMULTISELECT, FOS_FILEMUSTEXIST,
            FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_PICKFOLDERS, FileOpenDialog,
        },
    };
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let result = (|| -> Result<_> {
            let picker: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            let flags = picker.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR;
            if folder {
                picker.SetOptions(flags | FOS_PICKFOLDERS)?;
                picker.SetTitle(w!("选择导出目录"))?;
            } else {
                picker.SetOptions(flags | FOS_ALLOWMULTISELECT | FOS_FILEMUSTEXIST)?;
                picker.SetTitle(w!("选择要批量导出的图片"))?;
                picker.SetFileTypes(&[COMDLG_FILTERSPEC {
                    pszName: w!("图片文件"),
                    pszSpec: w!("*.jpg;*.jpeg;*.jpe;*.png;*.webp;*.bmp;*.gif;*.tif;*.tiff;*.heic;*.heif;*.avif;*.svg;*.svgz;*.ico;*.tga;*.qoi;*.dng;*.jxr;*.wdp;*.hdp"),
                }])?;
            }
            callback(&picker)
        })();
        CoUninitialize();
        result
    }
}

/// Shell paths are copied before COM is released. Cancel leaves the current selection intact.
pub fn export_picker(hwnd: HWND, folder: bool) -> Result<Option<Vec<PathBuf>>> {
    use windows::Win32::{System::Com::CoTaskMemFree, UI::Shell::SIGDN_FILESYSPATH};
    with_export_picker(folder, |picker| unsafe {
        if let Err(e) = picker.Show(Some(hwnd)) {
            if e.code()
                == windows::core::HRESULT::from_components(
                    1,
                    7,
                    windows::Win32::Foundation::ERROR_CANCELLED.0,
                )
            {
                return Ok(None);
            }
            return Err(e.into());
        }
        let items = picker.GetResults()?;
        let mut paths = Vec::new();
        for i in 0..items.GetCount()? {
            let ptr = items.GetItemAt(i)?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let path = std::ffi::OsString::from_wide(ptr.as_wide());
            CoTaskMemFree(Some(ptr.0.cast()));
            paths.push(PathBuf::from(path));
        }
        Ok((!paths.is_empty()).then_some(paths))
    })
}

#[test]
#[ignore = "requires the Windows desktop shell"]
fn native_export_pickers_use_distinct_selection_modes() {
    use windows::Win32::UI::Shell::{
        FOS_ALLOWMULTISELECT, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_PICKFOLDERS,
    };
    for folder in [true, false] {
        let flags =
            with_export_picker(folder, |picker| unsafe { Ok(picker.GetOptions()?) }).unwrap();
        assert_eq!(flags.contains(FOS_PICKFOLDERS), folder);
        assert_eq!(flags.contains(FOS_ALLOWMULTISELECT), !folder);
        assert!(flags.contains(FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR));
    }
}
