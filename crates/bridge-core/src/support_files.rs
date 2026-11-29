//! Transient, bounded private attachment transfers; never journal file contents.
use crate::*;
pub const CHUNK_BYTES: usize = 24 * 1024;
pub const MAX_FILE_BYTES: u32 = 150 * 1024 * 1024;
pub const MAX_TOTAL_FILE_BYTES: u32 = 150 * 1024 * 1024;
#[derive(Clone, Serialize, Deserialize, JsonSchema, TS)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum FileAction {
    Policy,
    Initiate {
        filename: String,
        bytes: String,
        sha256: String,
        content_type: String,
    },
    Status {
        upload_id: String,
    },
    Chunk {
        upload_id: String,
        offset: u32,
        hex: String,
    },
    Commit {
        upload_id: String,
    },
    Download {
        file_id: String,
    },
    DownloadChunk {
        transfer_id: String,
        offset: u32,
    },
    Release {
        transfer_id: String,
    },
}
#[derive(Clone, Serialize, Deserialize, JsonSchema, TS)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FileResult {
    Policy {
        limits: FileLimits,
        allowed_extensions: Vec<String>,
        expected_response_hours: u32,
    },
    Upload {
        upload: UploadView,
    },
    Offset {
        upload_id: String,
        offset: u32,
    },
    Download {
        transfer_id: String,
        bytes: u32,
    },
    Chunk {
        transfer_id: String,
        offset: u32,
        hex: String,
    },
    Released,
}
#[derive(Clone, Serialize, Deserialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct FileLimits {
    pub text_characters: u32,
    pub files_per_message: u32,
    pub file_bytes: u32,
    pub total_file_bytes: u32,
}
#[derive(Clone, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UploadView {
    pub id: String,
    pub state: String,
    pub filename: String,
    pub expected_bytes: String,
    pub content_type: String,
    pub sha256: String,
    pub rejection_code: Option<String>,
    pub expires_at: String,
    pub content_path: String,
    pub status_path: String,
}
pub fn validate(action: &FileAction) -> Result<(), String> {
    let id = match action {
        FileAction::Initiate {
            filename,
            bytes,
            sha256,
            content_type,
        } => {
            if filename.is_empty()
                || filename.chars().count() > 256
                || filename.chars().any(char::is_control)
                || filename.contains(['/', '\\'])
                || content_type.is_empty()
                || content_type.len() > 128
                || content_type.chars().any(char::is_control)
                || bytes
                    .parse::<u32>()
                    .ok()
                    .is_none_or(|b| b == 0 || b > MAX_FILE_BYTES)
                || sha256.len() != 64
                || !sha256
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            {
                return Err("Invalid support upload metadata".into());
            }
            None
        }
        FileAction::Chunk {
            upload_id,
            hex,
            offset,
        } => {
            if hex.is_empty()
                || hex.len() > CHUNK_BYTES * 2
                || !hex.len().is_multiple_of(2)
                || !hex
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                || *offset > MAX_FILE_BYTES
            {
                return Err("Invalid support file chunk".into());
            }
            Some(upload_id)
        }
        FileAction::Status { upload_id } | FileAction::Commit { upload_id } => Some(upload_id),
        FileAction::Download { file_id } => Some(file_id),
        FileAction::DownloadChunk { transfer_id, .. } | FileAction::Release { transfer_id } => {
            Some(transfer_id)
        }
        FileAction::Policy => None,
    };
    if id.is_some_and(|id| uuid::Uuid::parse_str(id).is_err()) {
        return Err("Invalid support file identity".into());
    }
    Ok(())
}
