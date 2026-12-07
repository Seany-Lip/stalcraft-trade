use std::fs::File;
use std::io::Write;
use std::path::Path;

use windows::core::{w, PCWSTR};
use windows::Win32::Networking::WinHttp::*;

pub struct Response {
    pub status: u32,
    pub body: Vec<u8>,
}

pub fn get(url: &str, headers: &[(&str, &str)]) -> Result<Response, String> {
    request("GET", url, headers, None, 20_000)
}

pub fn post(url: &str, headers: &[(&str, &str)], body: &[u8]) -> Result<Response, String> {
    request("POST", url, headers, Some(body), 20_000)
}

pub fn download_to(url: &str, dest: &Path, progress: &dyn Fn(u64, Option<u64>)) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = dest.with_extension("part");
    let result = (|| {
        let mut file = File::create(&tmp).map_err(|e| e.to_string())?;
        let status = request_io("GET", url, &[("User-Agent", "stalcraft-trade")], None, 120_000, |chunk, total, got| {
            file.write_all(chunk).map_err(|e| e.to_string())?;
            progress(got, total);
            Ok(())
        })?;
        if status != 200 {
            return Err(format!("скачивание {url}: {status}"));
        }
        file.flush().map_err(|e| e.to_string())?;
        drop(file);
        std::fs::rename(&tmp, dest).map_err(|e| e.to_string())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

fn request(method: &str, url: &str, headers: &[(&str, &str)], body: Option<&[u8]>, receive_ms: i32) -> Result<Response, String> {
    let mut out = Vec::new();
    let status = request_io(method, url, headers, body, receive_ms, |chunk, _, _| {
        out.extend_from_slice(chunk);
        Ok(())
    })?;
    Ok(Response { status, body: maybe_gunzip(out) })
}

fn request_io(
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: Option<&[u8]>,
    receive_ms: i32,
    mut on_chunk: impl FnMut(&[u8], Option<u64>, u64) -> Result<(), String>,
) -> Result<u32, String> {
    let (https, host, port, path) = split_url(url)?;
    unsafe {
        let session = Internet::new(WinHttpOpen(
            w!("stalcraft-trade"),
            WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ))?;
        let _ = WinHttpSetTimeouts(session.0, 8_000, 8_000, 20_000, receive_ms);
        let host_w = wide(&host);
        let connect = Internet::new(WinHttpConnect(session.0, PCWSTR(host_w.as_ptr()), port, 0))?;
        let method_w = wide(method);
        let path_w = wide(&path);
        let flags = if https { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
        let request = Internet::new(WinHttpOpenRequest(
            connect.0,
            PCWSTR(method_w.as_ptr()),
            PCWSTR(path_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        ))?;
        let flag = (WINHTTP_DECOMPRESSION_FLAG_GZIP | WINHTTP_DECOMPRESSION_FLAG_DEFLATE).to_le_bytes();
        let _ = WinHttpSetOption(Some(request.0.cast()), WINHTTP_OPTION_DECOMPRESSION, Some(&flag));
        let header = headers.iter().map(|(k, v)| format!("{k}: {v}\r\n")).collect::<String>();
        let header_w: Vec<u16> = header.encode_utf16().collect();
        let (ptr, len) = match body {
            Some(b) if !b.is_empty() => (Some(b.as_ptr().cast()), b.len() as u32),
            _ => (None, 0),
        };
        WinHttpSendRequest(
            request.0,
            if header_w.is_empty() { None } else { Some(header_w.as_slice()) },
            ptr,
            len,
            len,
            0,
        )
        .map_err(|e| e.to_string())?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(|e| e.to_string())?;
        let status = query_status(request.0)?;
        let total = query_length(request.0);
        let mut got = 0u64;
        loop {
            let mut avail = 0u32;
            WinHttpQueryDataAvailable(request.0, &mut avail).map_err(|e| e.to_string())?;
            if avail == 0 {
                break;
            }
            let mut buf = vec![0u8; avail as usize];
            let mut read = 0u32;
            WinHttpReadData(request.0, buf.as_mut_ptr().cast(), avail, &mut read).map_err(|e| e.to_string())?;
            if read == 0 {
                break;
            }
            buf.truncate(read as usize);
            got += read as u64;
            on_chunk(&buf, total, got)?;
        }
        Ok(status)
    }
}

fn query_status(request: *mut core::ffi::c_void) -> Result<u32, String> {
    unsafe {
        let mut status = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            request,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut status as *mut u32).cast()),
            &mut size,
            std::ptr::null_mut(),
        )
        .map_err(|e| e.to_string())?;
        Ok(status)
    }
}

fn query_length(request: *mut core::ffi::c_void) -> Option<u64> {
    unsafe {
        let mut buf = [0u16; 32];
        let mut size = (buf.len() * 2) as u32;
        if WinHttpQueryHeaders(
            request,
            WINHTTP_QUERY_CONTENT_LENGTH,
            PCWSTR::null(),
            Some(buf.as_mut_ptr().cast()),
            &mut size,
            std::ptr::null_mut(),
        )
        .is_err()
        {
            return None;
        }
        let n = (size as usize / 2).min(buf.len());
        let text = String::from_utf16_lossy(&buf[..n]);
        text.trim_matches(char::from(0)).trim().parse().ok()
    }
}

fn maybe_gunzip(body: Vec<u8>) -> Vec<u8> {
    if body.len() < 2 || body[0] != 0x1f || body[1] != 0x8b {
        return body;
    }
    use std::io::Read;
    let mut dec = flate2::read::GzDecoder::new(&body[..]);
    let mut out = Vec::new();
    if dec.read_to_end(&mut out).is_ok() && !out.is_empty() {
        out
    } else {
        body
    }
}

fn split_url(url: &str) -> Result<(bool, String, u16, String), String> {
    let (https, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return Err(format!("плохой адрес {url}"));
    };
    let (hostport, path) = match rest.find('/') {
        Some(i) => (&rest[..i], rest[i..].to_string()),
        None => (rest, "/".to_string()),
    };
    if hostport.is_empty() {
        return Err(format!("плохой адрес {url}"));
    }
    let (host, port) = if let Some((h, p)) = hostport.rsplit_once(':') {
        if h.contains(':') {
            (hostport.to_string(), if https { 443 } else { 80 })
        } else {
            (h.to_string(), p.parse().unwrap_or(if https { 443 } else { 80 }))
        }
    } else {
        (hostport.to_string(), if https { 443 } else { 80 })
    };
    Ok((https, host, port, path))
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

struct Internet(*mut core::ffi::c_void);

impl Internet {
    fn new(handle: *mut core::ffi::c_void) -> Result<Self, String> {
        if handle.is_null() {
            return Err(windows::core::Error::from_win32().to_string());
        }
        Ok(Self(handle))
    }
}

impl Drop for Internet {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}

pub fn form_encode(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}
