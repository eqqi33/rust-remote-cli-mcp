use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use serde_json::{Value, json};

use crate::domain::security::push_audit;
use crate::protocol::android::transport::ClientTransport;

const MAX_FILE_TRANSFER_BYTES: u64 = 50 * 1024 * 1024; // 50 MB cap
const FILE_DOWNLOAD_CHUNK_BYTES: usize = 24 * 1024; // ~32 KB base64 per frame

struct ActiveUpload {
    transfer_id: String,
    file: File,
    saved_path: PathBuf,
    written: u64,
}

#[derive(Default)]
pub struct FileTransferSession {
    active_upload: Option<ActiveUpload>,
}

impl FileTransferSession {
    pub fn send_file_list(&self, tls: &mut ClientTransport, req_path: Option<&str>) {
        let resp = build_file_list_json(req_path);
        let _ = tls.write_json(&resp);
    }

    pub fn stream_download(
        &self,
        tls: &mut ClientTransport,
        req_path: &str,
        audit_logs: &Arc<Mutex<VecDeque<String>>>,
    ) -> Result<(), String> {
        stream_file_to_client(tls, req_path, audit_logs)
    }

    pub fn start_upload(
        &mut self,
        tls: &mut ClientTransport,
        transfer_id: String,
        name: &str,
        size: u64,
    ) {
        self.active_upload = None;
        if size > MAX_FILE_TRANSFER_BYTES {
            let _ = tls.write_json(&json!({
                "type": "file_upload_ack",
                "transfer_id": transfer_id,
                "ok": false,
                "error": "File melebihi batas 50 MB"
            }));
            return;
        }
        match open_upload_target(name) {
            Ok((file, saved_path)) => {
                self.active_upload = Some(ActiveUpload {
                    transfer_id,
                    file,
                    saved_path,
                    written: 0,
                });
            }
            Err(e) => {
                let _ = tls.write_json(&json!({
                    "type": "file_upload_ack",
                    "transfer_id": transfer_id,
                    "ok": false,
                    "error": e
                }));
            }
        }
    }

    pub fn write_upload_chunk(&mut self, transfer_id: &str, data_b64: &str) {
        if let Some(up) = self.active_upload.as_mut() {
            if up.transfer_id == transfer_id {
                if let Ok(raw) = B64.decode(data_b64.as_bytes()) {
                    if up.written + (raw.len() as u64) <= MAX_FILE_TRANSFER_BYTES
                        && up.file.write_all(&raw).is_ok()
                    {
                        up.written += raw.len() as u64;
                    }
                }
            }
        }
    }

    pub fn finish_upload(
        &mut self,
        tls: &mut ClientTransport,
        transfer_id: &str,
        audit_logs: &Arc<Mutex<VecDeque<String>>>,
    ) -> bool {
        if let Some(mut up) = self.active_upload.take() {
            if up.transfer_id == transfer_id {
                let _ = up.file.flush();
                let saved_str = up.saved_path.display().to_string();
                push_audit(
                    audit_logs,
                    &format!(
                        "[Android] File uploaded ({} bytes) -> {saved_str}",
                        up.written
                    ),
                );
                let _ = tls.write_json(&json!({
                    "type": "file_upload_ack",
                    "transfer_id": transfer_id,
                    "ok": true,
                    "saved_path": saved_str,
                    "bytes": up.written
                }));
                return true;
            }
        }
        false
    }
}

fn user_home_dir() -> PathBuf {
    std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."))
}

pub fn sanitize_filename(raw: &str) -> String {
    let base = Path::new(raw)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("upload.bin");
    let clean: String = base
        .chars()
        .filter(|c| !matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') && !c.is_control())
        .take(160)
        .collect();
    if clean.is_empty() || clean == "." || clean == ".." {
        "upload.bin".to_string()
    } else {
        clean
    }
}

fn open_upload_target(raw_name: &str) -> Result<(File, PathBuf), String> {
    let home = user_home_dir();
    let downloads = home.join("Downloads");
    let dir = if downloads.is_dir() {
        downloads.join("RustRemote")
    } else {
        home.join("RustRemote")
    };
    fs::create_dir_all(&dir).map_err(|e| format!("create upload dir: {e}"))?;
    let safe_name = sanitize_filename(raw_name);
    let mut target = dir.join(&safe_name);
    if target.exists() {
        let ts = chrono::Local::now().format("%Y%m%d_%H%M%S");
        target = dir.join(format!("{ts}_{safe_name}"));
    }
    let file = File::create(&target).map_err(|e| format!("create file: {e}"))?;
    Ok((file, target))
}

fn build_file_list_json(req_path: Option<&str>) -> Value {
    let dir = match req_path.map(str::trim).filter(|s| !s.is_empty()) {
        Some(p) => PathBuf::from(p),
        None => {
            let home = user_home_dir();
            let dl = home.join("Downloads");
            if dl.is_dir() { dl } else { home }
        }
    };
    let parent = dir.parent().map(|p| p.display().to_string());
    let mut entries = Vec::new();
    if let Ok(rd) = fs::read_dir(&dir) {
        for ent in rd.flatten().take(200) {
            if let Ok(meta) = ent.metadata() {
                let name = ent.file_name().to_string_lossy().to_string();
                entries.push((
                    !meta.is_dir(),
                    name.to_lowercase(),
                    json!({
                        "name": name,
                        "path": ent.path().display().to_string(),
                        "is_dir": meta.is_dir(),
                        "size": meta.len(),
                    }),
                ));
            }
        }
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let items: Vec<Value> = entries.into_iter().map(|(_, _, v)| v).collect();
    json!({
        "type": "file_list_res",
        "path": dir.display().to_string(),
        "parent": parent,
        "entries": items,
    })
}

fn stream_file_to_client(
    tls: &mut ClientTransport,
    req_path: &str,
    audit_logs: &Arc<Mutex<VecDeque<String>>>,
) -> Result<(), String> {
    let path = PathBuf::from(req_path.trim());
    let meta = match fs::metadata(&path) {
        Ok(m) if m.is_file() => m,
        Ok(_) => {
            let _ = tls.write_json(&json!({"type":"file_download_end","ok":false,"error":"Bukan file reguler"}));
            return Ok(());
        }
        Err(e) => {
            let _ = tls.write_json(&json!({"type":"file_download_end","ok":false,"error":format!("Gagal baca file: {e}")}));
            return Ok(());
        }
    };
    if meta.len() > MAX_FILE_TRANSFER_BYTES {
        let _ = tls.write_json(&json!({"type":"file_download_end","ok":false,"error":"File melebihi batas 50 MB"}));
        return Ok(());
    }
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("download.bin")
        .to_string();
    let mut file = match File::open(&path) {
        Ok(f) => f,
        Err(e) => {
            let _ = tls.write_json(&json!({"type":"file_download_end","ok":false,"error":format!("Gagal buka file: {e}")}));
            return Ok(());
        }
    };

    tls.write_json(&json!({"type":"file_download_start","name":name,"size":meta.len()}))?;
    let mut buf = vec![0u8; FILE_DOWNLOAD_CHUNK_BYTES];
    loop {
        let n = file.read(&mut buf).map_err(|e| format!("read file: {e}"))?;
        if n == 0 {
            break;
        }
        let chunk_b64 = B64.encode(&buf[..n]);
        tls.write_json(&json!({"type":"file_download_chunk","data_b64":chunk_b64}))?;
    }
    tls.write_json(&json!({"type":"file_download_end","ok":true,"name":name,"size":meta.len()}))?;
    push_audit(
        audit_logs,
        &format!("[Android] File downloaded ({} bytes): {}", meta.len(), path.display()),
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_filename_strips_traversal_and_illegal_chars() {
        assert_eq!(sanitize_filename("../../evil:file*.txt"), "evilfile.txt");
        assert_eq!(sanitize_filename(".."), "upload.bin");
        assert_eq!(sanitize_filename("."), "upload.bin");
        assert_eq!(sanitize_filename(""), "upload.bin");
        assert_eq!(sanitize_filename("a\x00b\nc.txt"), "abc.txt");
        assert_eq!(sanitize_filename("report_2026.pdf"), "report_2026.pdf");
        let long_name = format!("{}.bin", "a".repeat(200));
        assert!(sanitize_filename(&long_name).len() <= 160);
    }

    #[test]
    fn build_file_list_sorts_directories_before_files() {
        let dir = std::env::temp_dir().join(format!("rr-files-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("zeta_folder")).unwrap();
        fs::write(dir.join("alpha.txt"), b"hello").unwrap();

        let res = build_file_list_json(Some(&dir.display().to_string()));
        assert_eq!(res["type"], "file_list_res");
        let entries = res["entries"].as_array().unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0]["name"], "zeta_folder");
        assert_eq!(entries[0]["is_dir"], true);
        assert_eq!(entries[1]["name"], "alpha.txt");
        assert_eq!(entries[1]["is_dir"], false);
        assert_eq!(entries[1]["size"], 5);

        let _ = fs::remove_dir_all(&dir);
    }
}
