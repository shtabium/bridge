//! Private file bytes exist only in bounded, expiring helper memory. No disk cache or journal.
use crate::hosted::CoreClient;
use bridge_core::{support::SupportRequest, support_files::*};
use reqwest::Method;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};
const MAX_SESSIONS: usize = 8;
const MAX_MEMORY: usize = MAX_TOTAL_FILE_BYTES as usize;
struct Transfer {
    scope: String,
    bytes: Vec<u8>,
    upload: Option<UploadView>,
    size: usize,
    touched: Instant,
}
static TRANSFERS: OnceLock<Mutex<HashMap<String, Transfer>>> = OnceLock::new();
fn transfers() -> Result<std::sync::MutexGuard<'static, HashMap<String, Transfer>>, String> {
    let mut state = TRANSFERS
        .get_or_init(Default::default)
        .lock()
        .map_err(|_| "File transfer state unavailable")?;
    state.retain(|_, t| t.touched.elapsed() < Duration::from_secs(300));
    Ok(state)
}
pub fn clear_transfers() {
    if let Ok(mut state) = transfers() {
        state.clear();
    }
}
fn insert(
    id: String,
    scope: &str,
    bytes: Vec<u8>,
    upload: Option<UploadView>,
    size: usize,
) -> Result<(), String> {
    let mut state = transfers()?;
    let id = format!("{scope}|{id}");
    if let Some(existing) = state.get_mut(&id) {
        if existing.scope != scope
            || existing.size != size
            || existing.upload.as_ref().map(|v| &v.sha256) != upload.as_ref().map(|v| &v.sha256)
        {
            return Err("File transfer identity conflict".into());
        }
        existing.touched = Instant::now();
        return Ok(());
    }
    if state.len() >= MAX_SESSIONS
        || state.values().map(|t| t.size).sum::<usize>() + size > MAX_MEMORY
    {
        return Err("Finish or release another file transfer first".into());
    }
    state.insert(
        id,
        Transfer {
            scope: scope.into(),
            bytes,
            upload,
            size,
            touched: Instant::now(),
        },
    );
    Ok(())
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PublicPolicy {
    support: Policy,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Policy {
    limits: CoreFileLimits,
    allowed_file_extensions: Vec<String>,
    expected_response_hours: u32,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CoreFileLimits {
    text_characters: u32,
    files_per_message: u32,
    file_bytes: u32,
    total_file_bytes: u32,
}
async fn policy(client: &CoreClient, token: &str) -> Result<Policy, String> {
    let policy: PublicPolicy = client
        .request(
            Method::GET,
            "/v1/support/widget/policy",
            None,
            None,
            Some(token),
        )
        .await?;
    let p = policy.support;
    if p.limits.text_characters == 0
        || p.limits.text_characters > 20000
        || p.limits.files_per_message == 0
        || p.limits.files_per_message > 10
        || p.limits.file_bytes == 0
        || p.limits.file_bytes > MAX_FILE_BYTES
        || p.limits.total_file_bytes < p.limits.file_bytes
        || p.limits.total_file_bytes > MAX_TOTAL_FILE_BYTES
    {
        return Err("Invalid Core support policy".into());
    }
    Ok(p)
}
fn view(upload: UploadView, expected: &str) -> Result<UploadView, String> {
    uuid::Uuid::parse_str(&upload.id).map_err(|_| "Invalid Core upload identity")?;
    validate(&FileAction::Initiate {
        filename: upload.filename.clone(),
        bytes: upload.expected_bytes.clone(),
        sha256: upload.sha256.clone(),
        content_type: upload.content_type.clone(),
    })?;
    if (!expected.is_empty() && upload.id != expected)
        || upload.content_path != format!("/v1/support/widget/uploads/{}/content", upload.id)
        || upload.status_path != format!("/v1/support/widget/uploads/{}", upload.id)
        || ![
            "pending",
            "uploading",
            "quarantined",
            "scanning",
            "ready",
            "rejected",
            "expired",
        ]
        .contains(&upload.state.as_str())
        || chrono::DateTime::parse_from_rfc3339(&upload.expires_at).is_err()
    {
        return Err("Invalid Core upload receipt".into());
    }
    Ok(upload)
}
fn decode(hex: &str) -> Result<Vec<u8>, String> {
    if !hex.len().is_multiple_of(2) {
        return Err("Invalid binary chunk".into());
    }
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).map_err(|_| "Invalid binary chunk".into()))
        .collect()
}
fn encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
pub async fn command(
    client: &CoreClient,
    token: &str,
    request: &SupportRequest,
    action: &FileAction,
) -> Result<FileResult, String> {
    validate(action)?;
    let scope = format!(
        "{}:{}:{}",
        client.transfer_scope(),
        request.customer_id,
        serde_json::to_string(&request.context).map_err(|_| "Invalid transfer context")?
    );
    match action {
        FileAction::Policy => {
            let p = policy(client, token).await?;
            Ok(FileResult::Policy {
                limits: FileLimits {
                    text_characters: p.limits.text_characters,
                    files_per_message: p.limits.files_per_message,
                    file_bytes: p.limits.file_bytes,
                    total_file_bytes: p.limits.total_file_bytes,
                },
                allowed_extensions: p.allowed_file_extensions,
                expected_response_hours: p.expected_response_hours,
            })
        }
        FileAction::Initiate {
            filename,
            bytes,
            sha256,
            content_type,
        } => {
            let p = policy(client, token).await?;
            let size = bytes.parse::<usize>().map_err(|_| "Invalid file size")?;
            if size > p.limits.file_bytes as usize {
                return Err("File is outside current Core policy".into());
            }
            let upload: UploadView = client.request(Method::POST, "/v1/support/widget/uploads", Some(&request.request_id),
                Some(&serde_json::json!({"filename":filename, "bytes":bytes,"sha256":sha256,"contentType":content_type})), Some(token)).await?;
            let upload = view(upload, "")?;
            if upload.filename != *filename
                || upload.expected_bytes != *bytes
                || upload.sha256 != *sha256
                || (["pending", "uploading"].contains(&upload.state.as_str())
                    && upload.content_type != *content_type)
            {
                return Err("Upload receipt does not match selected file".into());
            }
            if ["pending", "uploading"].contains(&upload.state.as_str()) {
                insert(
                    upload.id.clone(),
                    &scope,
                    Vec::new(),
                    Some(upload.clone()),
                    size,
                )?;
            }
            Ok(FileResult::Upload { upload })
        }
        FileAction::Status { upload_id } => {
            let upload = client
                .request(
                    Method::GET,
                    &format!("/v1/support/widget/uploads/{upload_id}"),
                    None,
                    None,
                    Some(token),
                )
                .await?;
            let upload = view(upload, upload_id)?;
            if !["pending", "uploading"].contains(&upload.state.as_str()) {
                transfers()?.remove(&format!("{scope}|{upload_id}"));
            }
            Ok(FileResult::Upload { upload })
        }
        FileAction::Chunk {
            upload_id,
            offset,
            hex,
        } => {
            let bytes = decode(hex)?;
            let mut state = transfers()?;
            let t = state
                .get_mut(&format!("{scope}|{upload_id}"))
                .filter(|t| t.scope == scope && t.upload.is_some())
                .ok_or("Reselect the original file to resume its upload")?;
            let start = *offset as usize;
            let end = start + bytes.len();
            if start > t.bytes.len()
                || end > t.size
                || (start < t.bytes.len() && t.bytes.get(start..end) != Some(bytes.as_slice()))
            {
                return Err("File chunk identity or offset conflict".into());
            }
            if start == t.bytes.len() {
                t.bytes.extend_from_slice(&bytes);
            }
            t.touched = Instant::now();
            Ok(FileResult::Offset {
                upload_id: upload_id.clone(),
                offset: end as u32,
            })
        }
        FileAction::Commit { upload_id } => {
            let (bytes, upload) = {
                let state = transfers()?;
                let t = state
                    .get(&format!("{scope}|{upload_id}"))
                    .filter(|t| t.scope == scope)
                    .ok_or("Reselect the original file to resume its upload")?;
                let upload = t.upload.as_ref().ok_or("Not an upload")?;
                if t.bytes.len() != t.size || encode(&Sha256::digest(&t.bytes)) != upload.sha256 {
                    return Err("File size or digest does not match original upload".into());
                }
                (t.bytes.clone(), upload.clone())
            };
            let result = client
                .file_content(
                    token,
                    upload_id,
                    Some(bytes),
                    upload
                        .expected_bytes
                        .parse()
                        .map_err(|_| "Invalid upload size")?,
                    |_| Ok(()),
                )
                .await?;
            let observed = view(
                serde_json::from_slice(&result).map_err(|_| "Invalid upload receipt")?,
                upload_id,
            )?;
            if observed.sha256 != upload.sha256 || observed.expected_bytes != upload.expected_bytes
            {
                return Err("Upload content receipt mismatch".into());
            }
            if ["quarantined", "scanning", "ready", "rejected", "expired"]
                .contains(&observed.state.as_str())
            {
                transfers()?.remove(&format!("{scope}|{upload_id}"));
            }
            Ok(FileResult::Upload { upload: observed })
        }
        FileAction::Download { file_id } => {
            let transfer_id = uuid::Uuid::new_v4().to_string();
            // Downloads use the existing file's size, independent of current upload policy.
            let downloaded = client
                .file_content(token, file_id, None, MAX_FILE_BYTES as usize, |size| {
                    insert(transfer_id.clone(), &scope, Vec::new(), None, size)
                })
                .await;
            let bytes = match downloaded {
                Ok(bytes) => bytes,
                Err(error) => {
                    transfers()?.remove(&format!("{scope}|{transfer_id}"));
                    return Err(error);
                }
            };
            let size = bytes.len();
            let mut state = transfers()?;
            let t = state
                .get_mut(&format!("{scope}|{transfer_id}"))
                .filter(|t| t.scope == scope)
                .ok_or("Download session expired")?;
            t.bytes = bytes;
            t.touched = Instant::now();
            Ok(FileResult::Download {
                transfer_id,
                bytes: size as u32,
            })
        }
        FileAction::DownloadChunk {
            transfer_id,
            offset,
        } => {
            let mut state = transfers()?;
            let t = state
                .get_mut(&format!("{scope}|{transfer_id}"))
                .filter(|t| t.scope == scope && t.upload.is_none())
                .ok_or("Download expired; request the file again")?;
            let start = *offset as usize;
            if start >= t.bytes.len() {
                return Err("Invalid download offset".into());
            }
            let end = (start + CHUNK_BYTES).min(t.bytes.len());
            t.touched = Instant::now();
            Ok(FileResult::Chunk {
                transfer_id: transfer_id.clone(),
                offset: *offset,
                hex: encode(&t.bytes[start..end]),
            })
        }
        FileAction::Release { transfer_id } => {
            let mut state = transfers()?;
            if state
                .get(&format!("{scope}|{transfer_id}"))
                .is_some_and(|t| t.scope != scope)
            {
                return Err("File transfer account changed".into());
            }
            state.remove(&format!("{scope}|{transfer_id}"));
            Ok(FileResult::Released)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        Json, Router,
        body::Bytes,
        extract::{DefaultBodyLimit, State},
        http::{HeaderMap, StatusCode},
        response::{IntoResponse, Response},
        routing::{get, post},
    };
    use bridge_core::*;
    use std::sync::Arc;
    const ID: &str = "11111111-1111-4111-8111-111111111111";
    const CUSTOMER: &str = "22222222-2222-4222-8222-222222222222";
    const KEY: &str = "support-upload-original-123456789";
    #[derive(Clone)]
    struct Server {
        upload: Arc<Mutex<Option<UploadView>>>,
        bytes: Arc<Vec<u8>>,
        ready: Arc<Mutex<bool>>,
    }
    fn auth(headers: &HeaderMap) {
        assert_eq!(headers["authorization"], "Bearer core-session");
    }
    async fn public_policy(headers: HeaderMap) -> Json<serde_json::Value> {
        auth(&headers);
        Json(serde_json::json!({
            "support": {
                "limits": {
                    "textCharacters": 20000,
                    "filesPerMessage": 10,
                    "fileBytes": MAX_FILE_BYTES,
                    "totalFileBytes": MAX_TOTAL_FILE_BYTES
                },
                "allowedFileExtensions": ["txt"],
                "expectedResponseHours": 24
            }
        }))
    }
    async fn initiate(
        State(s): State<Server>,
        headers: HeaderMap,
        Json(body): Json<serde_json::Value>,
    ) -> Json<UploadView> {
        auth(&headers);
        assert_eq!(headers["idempotency-key"], KEY);
        let mut current = s.upload.lock().unwrap();
        if let Some(view) = current.as_ref() {
            assert_eq!(view.sha256, body["sha256"].as_str().unwrap());
            return Json(view.clone());
        }
        let view = UploadView {
            id: ID.into(),
            state: "pending".into(),
            filename: body["filename"].as_str().unwrap().into(),
            expected_bytes: body["bytes"].as_str().unwrap().into(),
            content_type: body["contentType"].as_str().unwrap().into(),
            sha256: body["sha256"].as_str().unwrap().into(),
            rejection_code: None,
            expires_at: "2026-10-24T00:00:00Z".into(),
            content_path: format!("/v1/support/widget/uploads/{ID}/content"),
            status_path: format!("/v1/support/widget/uploads/{ID}"),
        };
        *current = Some(view.clone());
        Json(view)
    }
    async fn status(State(s): State<Server>, headers: HeaderMap) -> Json<UploadView> {
        auth(&headers);
        Json(s.upload.lock().unwrap().as_ref().unwrap().clone())
    }
    async fn content(
        State(s): State<Server>,
        headers: HeaderMap,
        bytes: Bytes,
    ) -> Json<UploadView> {
        auth(&headers);
        assert_eq!(headers["content-type"], "application/octet-stream");
        assert_eq!(
            headers["content-length"]
                .to_str()
                .unwrap()
                .parse::<usize>()
                .unwrap(),
            s.bytes.len()
        );
        assert_eq!(bytes.as_ref(), s.bytes.as_slice());
        let mut upload = s.upload.lock().unwrap();
        let view = upload.as_mut().unwrap();
        view.state = "quarantined".into();
        Json(view.clone())
    }
    async fn download(State(s): State<Server>, headers: HeaderMap) -> Response {
        auth(&headers);
        if !*s.ready.lock().unwrap() {
            return StatusCode::CONFLICT.into_response();
        }
        (
            [("content-type", "application/octet-stream")],
            s.bytes.as_ref().clone(),
        )
            .into_response()
    }
    fn request() -> SupportRequest {
        SupportRequest {
            api_version: 1,
            context: Context {
                installation_id: InstallationId("file-test-install".into()),
                host_id: HostId("file-test-host".into()),
                thread_id: None,
                session_id: None,
                process_generation: 1,
                target_id: None,
                renderer_generation: None,
            },
            customer_id: CUSTOMER.into(),
            request_id: KEY.into(),
            action: support::SupportAction::Files {
                request: FileAction::Policy,
            },
        }
    }
    async fn call(
        client: &CoreClient,
        request: &SupportRequest,
        action: FileAction,
    ) -> Result<FileResult, String> {
        command(client, "core-session", request, &action).await
    }
    #[tokio::test]
    async fn binary_upload_exposes_the_failure_reason_without_the_response_body() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client =
            CoreClient::new(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let app = Router::new().route(
            "/v1/support/widget/uploads/{id}/content",
            post(|| async { (StatusCode::PAYLOAD_TOO_LARGE, "private upstream response") }),
        );
        let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let error = client
            .file_content("core-session", ID, Some(vec![1]), 1, |_| Ok(()))
            .await
            .unwrap_err();
        assert_eq!(error, "File upload failed (Core code: file_size_exceeded).");
        task.abort();
    }

    #[tokio::test]
    async fn downloads_share_the_budget_without_requesting_upload_policy() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client =
            CoreClient::new(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let app = Router::new().route(
            "/v1/support/widget/files/{id}/content",
            get(|headers: HeaderMap| async move {
                auth(&headers);
                ([("content-type", "application/octet-stream")], "small file")
            }),
        );
        let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let r = request();
        let download = || call(&client, &r, FileAction::Download { file_id: ID.into() });
        let (first, second) = tokio::join!(download(), download());
        for result in [first, second] {
            let FileResult::Download { transfer_id, bytes } = result.unwrap() else {
                panic!("Expected a download");
            };
            assert_eq!(bytes, 10);
            call(&client, &r, FileAction::Release { transfer_id })
                .await
                .unwrap();
        }
        task.abort();
    }

    #[tokio::test]
    async fn full_configured_file_roundtrip_uses_private_core_and_bounded_chunks() {
        let bytes = Arc::new(vec![7_u8; MAX_FILE_BYTES as usize]);
        let server = Server {
            upload: Arc::new(Mutex::new(None)),
            bytes: bytes.clone(),
            ready: Arc::new(Mutex::new(false)),
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client =
            CoreClient::new(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let app = Router::new()
            .route("/v1/support/widget/policy", get(public_policy))
            .route("/v1/support/widget/uploads", post(initiate))
            .route("/v1/support/widget/uploads/{id}", get(status))
            .route("/v1/support/widget/uploads/{id}/content", post(content))
            .route("/v1/support/widget/files/{id}/content", get(download))
            .layer(DefaultBodyLimit::max(MAX_FILE_BYTES as usize + 1))
            .with_state(server.clone());
        let task = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        let r = request();
        let policy = call(&client, &r, FileAction::Policy).await.unwrap();
        assert_eq!(
            serde_json::to_value(policy).unwrap(),
            serde_json::json!({
                "kind": "policy",
                "limits": {
                    "text_characters": 20000,
                    "files_per_message": 10,
                    "file_bytes": MAX_FILE_BYTES,
                    "total_file_bytes": MAX_TOTAL_FILE_BYTES
                },
                "allowed_extensions": ["txt"],
                "expected_response_hours": 24
            })
        );
        let action = FileAction::Initiate {
            filename: "support.txt".into(),
            bytes: bytes.len().to_string(),
            sha256: encode(&Sha256::digest(bytes.as_slice())),
            content_type: "text/plain".into(),
        };
        for _ in 0..2 {
            assert!(matches!(
                call(&client, &r, action.clone()).await.unwrap(),
                FileResult::Upload { .. }
            ));
        }
        assert!(
            call(
                &client,
                &r,
                FileAction::Commit {
                    upload_id: ID.into()
                }
            )
            .await
            .is_err()
        );
        let mut foreign = r.clone();
        foreign.customer_id = uuid::Uuid::new_v4().to_string();
        assert!(
            call(
                &client,
                &foreign,
                FileAction::Chunk {
                    upload_id: ID.into(),
                    offset: 0,
                    hex: "07".into()
                }
            )
            .await
            .is_err()
        );
        for (n, part) in bytes.chunks(CHUNK_BYTES).enumerate() {
            let offset = (n * CHUNK_BYTES) as u32;
            let chunk = FileAction::Chunk {
                upload_id: ID.into(),
                offset,
                hex: encode(part),
            };
            let result = call(&client, &r, chunk.clone()).await.unwrap();
            assert!(
                matches!(result, FileResult::Offset { offset: end, .. } if end == offset + part.len() as u32)
            );
            if n == 0 {
                call(&client, &r, chunk).await.unwrap();
                assert!(
                    call(
                        &client,
                        &r,
                        FileAction::Chunk {
                            upload_id: ID.into(),
                            offset: 0,
                            hex: "08".into()
                        }
                    )
                    .await
                    .is_err()
                );
            }
        }
        let result = call(
            &client,
            &r,
            FileAction::Commit {
                upload_id: ID.into(),
            },
        )
        .await
        .unwrap();
        assert!(matches!(result, FileResult::Upload { upload } if upload.state == "quarantined"));
        for _ in 0..9 {
            assert!(
                call(&client, &r, FileAction::Download { file_id: ID.into() })
                    .await
                    .is_err()
            );
        }
        *server.ready.lock().unwrap() = true;
        let FileResult::Download {
            transfer_id,
            bytes: size,
        } = call(&client, &r, FileAction::Download { file_id: ID.into() })
            .await
            .unwrap()
        else {
            panic!("Expected bounded download");
        };
        assert_eq!(size as usize, bytes.len());
        assert!(
            call(
                &client,
                &foreign,
                FileAction::DownloadChunk {
                    transfer_id: transfer_id.clone(),
                    offset: 0
                }
            )
            .await
            .is_err()
        );
        for (n, part) in bytes.chunks(CHUNK_BYTES).enumerate() {
            let offset = (n * CHUNK_BYTES) as u32;
            let FileResult::Chunk { hex, .. } = call(
                &client,
                &r,
                FileAction::DownloadChunk {
                    transfer_id: transfer_id.clone(),
                    offset,
                },
            )
            .await
            .unwrap() else {
                panic!("Expected chunk");
            };
            assert_eq!(decode(&hex).unwrap(), part);
        }
        call(
            &client,
            &r,
            FileAction::Release {
                transfer_id: transfer_id.clone(),
            },
        )
        .await
        .unwrap();
        assert!(
            call(
                &client,
                &r,
                FileAction::DownloadChunk {
                    transfer_id,
                    offset: 0
                }
            )
            .await
            .is_err()
        );
        task.abort();
    }
    #[test]
    fn receipts_never_accept_remote_content_paths_or_invalid_policy_metadata() {
        let upload = UploadView {
            id: ID.into(),
            state: "ready".into(),
            filename: "support.txt".into(),
            expected_bytes: "10".into(),
            content_type: "text/plain".into(),
            sha256: "a".repeat(64),
            rejection_code: None,
            expires_at: "2026-10-24T00:00:00Z".into(),
            content_path: "https://other.invalid/content".into(),
            status_path: format!("/v1/support/widget/uploads/{ID}"),
        };
        assert!(view(upload, ID).is_err());
        assert!(
            validate(&FileAction::Chunk {
                upload_id: ID.into(),
                offset: 0,
                hex: "aa".repeat(CHUNK_BYTES + 1)
            })
            .is_err()
        );
        assert!(
            validate(&FileAction::Initiate {
                filename: "../secret.txt".into(),
                bytes: "1".into(),
                sha256: "a".repeat(64),
                content_type: "text/plain".into()
            })
            .is_err()
        );
    }
}
