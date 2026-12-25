// SPDX-License-Identifier: MPL-2.0
//! CUPS 2 client ABI shared by the desktop and Freedesktop runtime.
use std::{
    ffi::{CStr, CString, c_char, c_int},
    path::Path,
    ptr,
};

#[repr(C)]
struct OptionPair {
    name: *mut c_char,
    value: *mut c_char,
}
#[repr(C)]
struct Destination {
    name: *mut c_char,
    instance: *mut c_char,
    is_default: c_int,
    count: c_int,
    options: *mut OptionPair,
}

#[link(name = "libcups.so.2", kind = "dylib", modifiers = "+verbatim")]
unsafe extern "C" {
    fn cupsGetDests(out: *mut *mut Destination) -> c_int;
    fn cupsFreeDests(count: c_int, dests: *mut Destination);
    fn cupsPrintFile(
        name: *const c_char,
        file: *const c_char,
        title: *const c_char,
        count: c_int,
        options: *mut OptionPair,
    ) -> c_int;
    fn cupsLastErrorString() -> *const c_char;
}

pub fn printers() -> Vec<String> {
    let mut list = ptr::null_mut();
    let mut queues = vec![];
    // SAFETY: CUPS owns count contiguous records with terminated names until free.
    unsafe {
        let count = cupsGetDests(&mut list);
        if count > 0 {
            for dest in std::slice::from_raw_parts(list, count as usize) {
                if dest.instance.is_null() {
                    queues.push(CStr::from_ptr(dest.name).to_string_lossy().into_owned());
                }
            }
            cupsFreeDests(count, list);
        }
    }
    queues
}

pub fn submit(printer: &str, path: &Path, media: &str, copies: u8) -> Result<String, String> {
    let name = CString::new(printer).map_err(|e| e.to_string())?;
    let file = CString::new(path.as_os_str().as_encoded_bytes()).map_err(|e| e.to_string())?;
    let copies = CString::new(copies.to_string()).unwrap();
    let media = CString::new(media).unwrap();
    // cupsPrintFile expects sorted options. Their strings are borrowed for the call.
    let mut options = [
        (c"copies", copies.as_c_str()),
        (c"media", media.as_c_str()),
        (c"number-up", c"1"),
        (c"print-scaling", c"fit"),
        (c"sides", c"one-sided"),
    ]
    .map(|(k, v)| OptionPair {
        name: k.as_ptr().cast_mut(),
        value: v.as_ptr().cast_mut(),
    });
    // SAFETY: all buffers live through the synchronous call. Copy the thread-local
    // CUPS error before making any more library calls.
    unsafe {
        let id = cupsPrintFile(
            name.as_ptr(),
            file.as_ptr(),
            c"COSMIC PhotoLab".as_ptr(),
            options.len() as c_int,
            options.as_mut_ptr(),
        );
        if id > 0 {
            Ok(format!("Queued job {id} on {printer}."))
        } else {
            Err(format!(
                "CUPS: {}",
                CStr::from_ptr(cupsLastErrorString()).to_string_lossy()
            ))
        }
    }
}
